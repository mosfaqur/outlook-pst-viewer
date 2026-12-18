"""
merge_psts.py - High-speed multi-PST deduplication and merger engine.
Combines Nokia_Backup_25-06-2025.pst (15GB) and Nokia_Backup_2025-a.pst (51GB) into a single unified master database.
"""

import os
import sys
import time
import hashlib
import sqlite3
import logging
from typing import Set, Dict, Any, List

sys.path.insert(0, "/opt/outlook-pst")
sys.path.insert(0, "/root/nokia")
from pst_parser import PSTParser

logging.basicConfig(level=logging.INFO, format="%(asctime)s [%(levelname)s] %(message)s")
logger = logging.getLogger("pst_merger")

DB_PATH = os.environ.get("PST_DB_PATH", "/root/pst_index.db")

BASE_PST = "/root/Nokia_Backup_25-06-2025.pst"
HISTORICAL_PST = "/root/Nokia_Backup_2025-a.pst"
COMBINED_ALIAS = "/root/Nokia_Backup_Master_Combined.pst"


def compute_message_signature(folder_path: str, summary: Dict[str, Any]) -> str:
    subj = (summary.get("subject") or "").strip().lower()
    sender = (summary.get("sender_email") or summary.get("sender_name") or "").strip().lower()
    ts = str(summary.get("timestamp") or 0)
    num_att = str(summary.get("num_attachments") or 0)
    snippet = (summary.get("snippet") or "")[:50].strip().lower()

    raw_sig = f"{subj}|{sender}|{ts}|{num_att}|{snippet}"
    return hashlib.sha256(raw_sig.encode("utf-8", errors="ignore")).hexdigest()


def run_merge():
    start_time = time.time()
    logger.info("=== Starting PST Deduplication & Merging Pipeline ===")
    logger.info(f"Base Snapshot: {BASE_PST}")
    logger.info(f"Historical Archive: {HISTORICAL_PST}")

    conn = sqlite3.connect(DB_PATH, timeout=60.0)
    conn.row_factory = sqlite3.Row
    cur = conn.cursor()

    cur.execute("""
    CREATE TABLE IF NOT EXISTS message_signatures (
        sig TEXT PRIMARY KEY,
        msg_id INTEGER,
        pst_path TEXT NOT NULL,
        folder_path TEXT NOT NULL,
        msg_index INTEGER NOT NULL
    );
    """)
    cur.execute("CREATE INDEX IF NOT EXISTS idx_sig ON message_signatures(sig);")
    conn.commit()

    logger.info("Resetting combined alias database entries...")
    cur.execute("DELETE FROM messages WHERE pst_path = ?;", (COMBINED_ALIAS,))
    cur.execute("DELETE FROM attachments WHERE pst_path = ?;", (COMBINED_ALIAS,))
    cur.execute("DELETE FROM folders WHERE pst_path = ?;", (COMBINED_ALIAS,))
    cur.execute("DELETE FROM pst_meta WHERE pst_path = ?;", (COMBINED_ALIAS,))
    cur.execute("DELETE FROM message_signatures;")
    conn.commit()

    logger.info(f"Populating base snapshot ({BASE_PST}) into Master Combined...")
    cur.execute("""
    INSERT INTO messages (
        pst_path, folder_path, msg_index, subject, sender_name, sender_email,
        to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
        snippet, is_read, is_flagged
    )
    SELECT ?, folder_path, msg_index, subject, sender_name, sender_email,
           to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
           snippet, is_read, is_flagged
    FROM messages WHERE pst_path = ?;
    """, (COMBINED_ALIAS, BASE_PST))

    cur.execute("""
    INSERT INTO attachments (
        pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
        mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
    )
    SELECT ?, folder_path, msg_index, att_index, filename, size, formatted_size,
           mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
    FROM attachments WHERE pst_path = ?;
    """, (COMBINED_ALIAS, BASE_PST))

    cur.execute("""
    INSERT INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
    SELECT ?, folder_path, name, folder_type, message_count, subfolder_count, parent_path
    FROM folders WHERE pst_path = ?;
    """, (COMBINED_ALIAS, BASE_PST))
    conn.commit()

    existing_sigs: Set[str] = set()
    logger.info("Computing signatures for base messages...")
    cur.execute("""
    SELECT id, pst_path, folder_path, msg_index, subject, sender_name, sender_email, timestamp, num_attachments, snippet
    FROM messages WHERE pst_path = ?;
    """, (BASE_PST,))
    
    batch_sigs = []
    for r in cur.fetchall():
        sig = compute_message_signature(r["folder_path"], dict(r))
        existing_sigs.add(sig)
        batch_sigs.append((sig, r["id"], r["pst_path"], r["folder_path"], r["msg_index"]))
        
    cur.executemany("INSERT OR IGNORE INTO message_signatures (sig, msg_id, pst_path, folder_path, msg_index) VALUES (?, ?, ?, ?, ?);", batch_sigs)
    conn.commit()
    logger.info(f"Baseline signature database initialized with {len(existing_sigs)} base messages.")

    if not os.path.exists(HISTORICAL_PST):
        logger.warning(f"Historical file not found: {HISTORICAL_PST}")
        conn.close()
        return

    fname = os.path.basename(HISTORICAL_PST)
    logger.info(f"--- Scanning and Deduplicating: {fname} ---")

    parser = PSTParser(HISTORICAL_PST)
    parser.open()
    tree = parser.get_folder_tree()

    flat_folders = []
    def _collect(nodes):
        for n in nodes:
            flat_folders.append(n)
            if n.get("children"):
                _collect(n["children"])
    _collect(tree)

    logger.info(f"Found {len(flat_folders)} folders in {fname}.")

    # Collect existing folder paths in combined
    cur.execute("SELECT folder_path FROM folders WHERE pst_path = ?;", (COMBINED_ALIAS,))
    existing_folders = set(r["folder_path"] for r in cur.fetchall())

    pst_dups = 0
    pst_new = 0
    folder_idx = 0
    next_msg_idx = len(existing_sigs) + 10000

    for folder_info in flat_folders:
        folder_path = folder_info["path"]
        msg_count = folder_info["message_count"]
        folder_idx += 1

        if folder_path not in existing_folders:
            cur.execute("""
            INSERT OR IGNORE INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
            VALUES (?, ?, ?, ?, ?, ?, ?);
            """, (
                COMBINED_ALIAS,
                folder_path,
                folder_info.get("name", folder_path.split("/")[-1]),
                folder_info.get("type", "generic"),
                msg_count,
                folder_info.get("subfolder_count", 0),
                folder_info.get("parent_path")
            ))
            existing_folders.add(folder_path)

        if msg_count == 0:
            continue

        folder_obj = parser.get_folder_by_path(folder_path)
        if not folder_obj:
            continue

        batch_messages = []
        batch_attachments = []
        batch_sigs = []

        folder_dups = 0
        folder_new = 0

        for i in range(msg_count):
            try:
                with parser.lock:
                    msg = folder_obj.get_sub_message(i)
                    summary = parser._extract_message_summary(msg, folder_path, i)

                sig = compute_message_signature(folder_path, summary)

                if sig in existing_sigs:
                    folder_dups += 1
                    continue

                existing_sigs.add(sig)
                folder_new += 1
                next_msg_idx += 1
                current_idx = next_msg_idx

                msg_attachments = []
                if summary["num_attachments"] > 0:
                    with parser.lock:
                        for a_idx in range(summary["num_attachments"]):
                            try:
                                att = msg.get_attachment(a_idx)
                                att_info = parser._get_attachment_info(att, folder_path, i, a_idx)
                                msg_attachments.append(att_info)
                            except Exception:
                                pass

                batch_messages.append((
                    COMBINED_ALIAS,
                    folder_path,
                    current_idx,
                    summary["subject"],
                    summary["sender_name"],
                    summary["sender_email"],
                    summary["to_display"],
                    summary["cc_display"],
                    summary["date_str"],
                    summary["timestamp"],
                    1 if summary["has_attachments"] else 0,
                    summary["num_attachments"],
                    summary["snippet"],
                    1,
                    0
                ))

                for att_info in msg_attachments:
                    batch_attachments.append((
                        COMBINED_ALIAS,
                        folder_path,
                        current_idx,
                        att_info["att_index"],
                        att_info["filename"],
                        att_info["size"],
                        att_info["formatted_size"],
                        att_info["mime"],
                        att_info["extension"],
                        1 if att_info["is_image"] else 0,
                        1 if att_info["is_pdf"] else 0,
                        summary["subject"],
                        summary["sender_name"],
                        summary["date_str"],
                        summary["timestamp"]
                    ))

                batch_sigs.append((sig, current_idx, HISTORICAL_PST, folder_path, i))

            except Exception as e:
                logger.debug(f"Error inspecting msg {i} in {fname}:{folder_path}: {e}")

        pst_dups += folder_dups
        pst_new += folder_new

        if batch_messages:
            cur.executemany("""
            INSERT OR IGNORE INTO messages (
                pst_path, folder_path, msg_index, subject, sender_name, sender_email,
                to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
                snippet, is_read, is_flagged
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);
            """, batch_messages)

            if batch_attachments:
                cur.executemany("""
                INSERT OR IGNORE INTO attachments (
                    pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                    mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);
                """, batch_attachments)

            cur.executemany("INSERT OR IGNORE INTO message_signatures (sig, msg_id, pst_path, folder_path, msg_index) VALUES (?, ?, ?, ?, ?);", batch_sigs)
            conn.commit()

        if msg_count > 0:
            logger.info(f"[{folder_idx}/{len(flat_folders)}] {folder_path}: {msg_count} msgs -> {folder_new} new unique added, {folder_dups} duplicates eliminated.")

    parser.close()

    logger.info("Synchronizing FTS5 full-text search index for Master Combined archive...")
    cur.execute("DELETE FROM messages_fts;")
    cur.execute("""
    INSERT INTO messages_fts (rowid, subject, sender_name, sender_email, to_display, snippet)
    SELECT id, subject, sender_name, sender_email, to_display, snippet
    FROM messages;
    """)
    conn.commit()

    cur.execute("""
    UPDATE folders
    SET message_count = (
        SELECT COUNT(*) FROM messages m
        WHERE m.pst_path = folders.pst_path AND m.folder_path = folders.folder_path
    )
    WHERE pst_path = ?;
    """, (COMBINED_ALIAS,))

    cur.execute("SELECT COUNT(*) as total FROM messages WHERE pst_path = ?;", (COMBINED_ALIAS,))
    combined_total = cur.fetchone()["total"]

    cur.execute("SELECT COUNT(*) as total FROM attachments WHERE pst_path = ?;", (COMBINED_ALIAS,))
    combined_att_total = cur.fetchone()["total"]

    total_src_size = (os.path.getsize(BASE_PST) if os.path.exists(BASE_PST) else 0) + (os.path.getsize(HISTORICAL_PST) if os.path.exists(HISTORICAL_PST) else 0)

    cur.execute("""
    INSERT INTO pst_meta (pst_path, file_size, total_messages, indexed_messages, last_indexed_at, status)
    VALUES (?, ?, ?, ?, datetime('now'), 'complete')
    ON CONFLICT(pst_path) DO UPDATE SET
        file_size=excluded.file_size,
        total_messages=excluded.total_messages,
        indexed_messages=excluded.indexed_messages,
        status='complete';
    """, (COMBINED_ALIAS, total_src_size, combined_total, combined_total))

    conn.commit()
    conn.close()

    elapsed = round(time.time() - start_time, 2)
    logger.info("=== Merging & Deduplication Complete ===")
    logger.info(f"Total Unique Messages in Combined Archive: {combined_total:,}")
    logger.info(f"Total Combined Attachments: {combined_att_total:,}")
    logger.info(f"Total Duplicates Safely Eliminated: {pst_dups:,}")
    logger.info(f"Total New Unique Messages Recovered: {pst_new:,}")
    logger.info(f"Time Taken: {elapsed} seconds")


if __name__ == "__main__":
    run_merge()
