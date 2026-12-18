"""
indexer.py - High-speed SQLite + FTS5 metadata indexing engine for PST files.
Provides lightning-fast search, filtering, sorting, and pagination across tens of thousands of emails.
"""

import os
import re
import sqlite3
import threading
import time
import urllib.parse
import logging
from typing import Dict, List, Optional, Any, Tuple
from pst_parser import PSTParser

logger = logging.getLogger(__name__)


class PSTIndexer:
    """Manages SQLite indexing and full-text search for PST files."""

    def __init__(self, db_path: Optional[str] = None):
        if not db_path:
            db_path = os.environ.get("PST_DB_PATH", "/root/pst_index.db")
        self.db_path = os.path.abspath(db_path)
        self.lock = threading.RLock()
        self.indexing_thread: Optional[threading.Thread] = None
        self.is_indexing = False
        self.stop_indexing_flag = False
        self.progress = {
            "is_indexing": False,
            "total_messages": 0,
            "processed_messages": 0,
            "current_folder": "",
            "percent": 0.0,
            "start_time": 0.0,
            "elapsed_seconds": 0.0,
            "indexed_folders": 0
        }
        self._init_db()

    def _get_connection(self) -> sqlite3.Connection:
        conn = sqlite3.connect(self.db_path, check_same_thread=False, timeout=30.0)
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA journal_mode=WAL;")
        conn.execute("PRAGMA synchronous=NORMAL;")
        conn.execute("PRAGMA cache_size=-64000;")
        return conn

    def _init_db(self):
        with self.lock:
            conn = self._get_connection()
            cur = conn.cursor()

            # Folders Table
            cur.execute("""
            CREATE TABLE IF NOT EXISTS folders (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                name TEXT NOT NULL,
                folder_type TEXT NOT NULL,
                message_count INTEGER DEFAULT 0,
                subfolder_count INTEGER DEFAULT 0,
                parent_path TEXT,
                UNIQUE(pst_path, folder_path)
            );
            """)

            # Messages Table
            cur.execute("""
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                msg_index INTEGER NOT NULL,
                subject TEXT,
                sender_name TEXT,
                sender_email TEXT,
                to_display TEXT,
                cc_display TEXT,
                date_str TEXT,
                timestamp INTEGER DEFAULT 0,
                has_attachments INTEGER DEFAULT 0,
                num_attachments INTEGER DEFAULT 0,
                snippet TEXT,
                is_read INTEGER DEFAULT 1,
                is_flagged INTEGER DEFAULT 0,
                UNIQUE(pst_path, folder_path, msg_index)
            );
            """)

            cur.execute("CREATE INDEX IF NOT EXISTS idx_msgs_folder ON messages(pst_path, folder_path, timestamp DESC);")
            cur.execute("CREATE INDEX IF NOT EXISTS idx_msgs_timestamp ON messages(pst_path, timestamp DESC);")
            cur.execute("CREATE INDEX IF NOT EXISTS idx_msgs_flags ON messages(pst_path, folder_path, is_read, is_flagged, has_attachments);")

            # Full-Text Search Table (FTS5)
            cur.execute("""
            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                subject,
                sender_name,
                sender_email,
                to_display,
                snippet,
                content='messages',
                content_rowid='id'
            );
            """)

            # FTS Triggers
            cur.execute("""
            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES (new.id, new.subject, new.sender_name, new.sender_email, new.to_display, new.snippet);
            END;
            """)
            cur.execute("""
            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES ('delete', old.id, old.subject, old.sender_name, old.sender_email, old.to_display, old.snippet);
            END;
            """)
            cur.execute("""
            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES ('delete', old.id, old.subject, old.sender_name, old.sender_email, old.to_display, old.snippet);
                INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, to_display, snippet)
                VALUES (new.id, new.subject, new.sender_name, new.sender_email, new.to_display, new.snippet);
            END;
            """)

            # Attachments Table
            cur.execute("""
            CREATE TABLE IF NOT EXISTS attachments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pst_path TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                msg_index INTEGER NOT NULL,
                att_index INTEGER NOT NULL,
                filename TEXT NOT NULL,
                size INTEGER DEFAULT 0,
                formatted_size TEXT,
                mime TEXT,
                extension TEXT,
                is_image INTEGER DEFAULT 0,
                is_pdf INTEGER DEFAULT 0,
                subject TEXT,
                sender_name TEXT,
                date_str TEXT,
                timestamp INTEGER DEFAULT 0,
                UNIQUE(pst_path, folder_path, msg_index, att_index)
            );
            """)
            cur.execute("CREATE INDEX IF NOT EXISTS idx_att_folder ON attachments(pst_path, folder_path, msg_index);")
            cur.execute("CREATE INDEX IF NOT EXISTS idx_att_ext ON attachments(pst_path, extension, size DESC);")

            # PST Metadata Table
            cur.execute("""
            CREATE TABLE IF NOT EXISTS pst_meta (
                pst_path TEXT PRIMARY KEY,
                file_size INTEGER DEFAULT 0,
                total_messages INTEGER DEFAULT 0,
                indexed_messages INTEGER DEFAULT 0,
                last_indexed_at TEXT,
                status TEXT DEFAULT 'pending'
            );
            """)

            conn.commit()
            conn.close()

    def start_indexing(self, parser: PSTParser, force: bool = False):
        """Start background indexing worker for the given PST."""
        with self.lock:
            if self.is_indexing:
                logger.info("Indexing already running.")
                return

            self.stop_indexing_flag = False
            self.is_indexing = True
            self.progress = {
                "is_indexing": True,
                "total_messages": 0,
                "processed_messages": 0,
                "current_folder": "",
                "percent": 0.0,
                "start_time": time.time(),
                "elapsed_seconds": 0.0,
                "indexed_folders": 0
            }

            self.indexing_thread = threading.Thread(
                target=self._index_worker,
                args=(parser, force),
                daemon=True
            )
            self.indexing_thread.start()

    def _index_worker(self, parser: PSTParser, force: bool = False):
        pst_path = parser.pst_path
        logger.info(f"Starting index worker for: {pst_path}")
        conn = None

        try:
            tree = parser.get_folder_tree()

            flat_folders = []
            def _collect(nodes):
                for n in nodes:
                    flat_folders.append(n)
                    if n.get("children"):
                        _collect(n["children"])
            _collect(tree)

            total_messages_all = sum(f["message_count"] for f in flat_folders)
            self.progress["total_messages"] = total_messages_all

            conn = self._get_connection()
            cur = conn.cursor()

            # Check if already indexed
            cur.execute("SELECT indexed_messages, status FROM pst_meta WHERE pst_path = ?", (pst_path,))
            meta_row = cur.fetchone()
            if not force and meta_row and meta_row["status"] == "complete" and meta_row["indexed_messages"] >= total_messages_all:
                logger.info("PST already fully indexed.")
                self.progress["processed_messages"] = total_messages_all
                self.progress["percent"] = 100.0
                return

            # Save folders
            for f in flat_folders:
                cur.execute("""
                INSERT INTO folders (pst_path, folder_path, name, folder_type, message_count, subfolder_count, parent_path)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                ON CONFLICT(pst_path, folder_path) DO UPDATE SET
                    message_count=excluded.message_count,
                    subfolder_count=excluded.subfolder_count;
                """, (
                    pst_path,
                    f["path"],
                    f["name"],
                    f["type"],
                    f["message_count"],
                    f["subfolder_count"],
                    os.path.dirname(f["path"])
                ))
            conn.commit()

            file_size = os.path.getsize(pst_path) if os.path.exists(pst_path) else 0
            cur.execute("""
            INSERT INTO pst_meta (pst_path, file_size, total_messages, indexed_messages, last_indexed_at, status)
            VALUES (?, ?, ?, 0, datetime('now'), 'indexing')
            ON CONFLICT(pst_path) DO UPDATE SET
                file_size=excluded.file_size,
                total_messages=excluded.total_messages,
                status='indexing';
            """, (pst_path, file_size, total_messages_all))
            conn.commit()

            processed_count = 0
            batch_messages = []
            batch_attachments = []
            BATCH_SIZE = 250

            for folder_info in flat_folders:
                if self.stop_indexing_flag:
                    logger.info("Indexing stopped by user.")
                    break

                folder_path = folder_info["path"]
                msg_count = folder_info["message_count"]
                self.progress["current_folder"] = folder_info["name"]

                if msg_count == 0:
                    continue

                for i in range(msg_count):
                    if self.stop_indexing_flag:
                        break

                    try:
                        with parser.lock:
                            folder_obj = parser.get_folder_by_path(folder_path)
                            if not folder_obj:
                                continue
                            msg = folder_obj.get_sub_message(i)
                            summary = parser._extract_message_summary(msg, folder_path, i)

                            # Attachments inspection
                            msg_attachments = []
                            if summary["num_attachments"] > 0:
                                for a_idx in range(summary["num_attachments"]):
                                    try:
                                        att = msg.get_attachment(a_idx)
                                        att_info = parser._get_attachment_info(att, folder_path, i, a_idx)
                                        msg_attachments.append(att_info)
                                    except Exception as ae:
                                        logger.debug(f"Attachment index error: {ae}")

                        batch_messages.append((
                            pst_path,
                            folder_path,
                            i,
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
                                pst_path,
                                folder_path,
                                i,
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

                        processed_count += 1

                    except Exception as e:
                        logger.debug(f"Error extracting msg {i} in {folder_path}: {e}")
                        processed_count += 1

                    if len(batch_messages) >= BATCH_SIZE:
                        self._commit_batch(conn, batch_messages, batch_attachments)
                        batch_messages.clear()
                        batch_attachments.clear()

                        self.progress["processed_messages"] = processed_count
                        self.progress["percent"] = round((processed_count / max(1, total_messages_all)) * 100, 1)
                        self.progress["elapsed_seconds"] = round(time.time() - self.progress["start_time"], 1)

                self.progress["indexed_folders"] += 1

            if batch_messages:
                self._commit_batch(conn, batch_messages, batch_attachments)
                batch_messages.clear()
                batch_attachments.clear()

            cur.execute("""
            UPDATE pst_meta SET
                indexed_messages = ?,
                last_indexed_at = datetime('now'),
                status = 'complete'
            WHERE pst_path = ?;
            """, (processed_count, pst_path))
            conn.commit()

            self.progress["processed_messages"] = processed_count
            self.progress["percent"] = 100.0
            self.progress["elapsed_seconds"] = round(time.time() - self.progress["start_time"], 1)
            logger.info(f"Indexing completed for {pst_path}: {processed_count} messages in {self.progress['elapsed_seconds']}s")

        except Exception as e:
            logger.error(f"Error during indexing: {e}", exc_info=True)
        finally:
            try:
                conn.close()
            except Exception:
                pass
            self.is_indexing = False
            self.progress["is_indexing"] = False

    def _commit_batch(self, conn: sqlite3.Connection, messages: List[Tuple], attachments: List[Tuple]):
        try:
            cur = conn.cursor()
            cur.executemany("""
            INSERT INTO messages (
                pst_path, folder_path, msg_index, subject, sender_name, sender_email,
                to_display, cc_display, date_str, timestamp, has_attachments, num_attachments,
                snippet, is_read, is_flagged
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(pst_path, folder_path, msg_index) DO UPDATE SET
                subject=excluded.subject,
                sender_name=excluded.sender_name,
                sender_email=excluded.sender_email,
                to_display=excluded.to_display,
                cc_display=excluded.cc_display,
                date_str=excluded.date_str,
                timestamp=excluded.timestamp,
                has_attachments=excluded.has_attachments,
                num_attachments=excluded.num_attachments,
                snippet=excluded.snippet;
            """, messages)

            if attachments:
                cur.executemany("""
                INSERT INTO attachments (
                    pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                    mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                ON CONFLICT(pst_path, folder_path, msg_index, att_index) DO UPDATE SET
                    filename=excluded.filename,
                    size=excluded.size,
                    formatted_size=excluded.formatted_size,
                    mime=excluded.mime,
                    extension=excluded.extension,
                    is_image=excluded.is_image,
                    is_pdf=excluded.is_pdf,
                    subject=excluded.subject,
                    sender_name=excluded.sender_name,
                    date_str=excluded.date_str,
                    timestamp=excluded.timestamp;
                """, attachments)

            conn.commit()
        except Exception as e:
            logger.error(f"Batch commit error: {e}")

    @staticmethod
    def _append_message_filters(
        where_clauses: List[str],
        params: List[Any],
        folder_path: Optional[str] = None,
        filter_type: str = "all",
        has_attachment: Optional[bool] = None,
        date_from: Optional[int] = None,
        date_to: Optional[int] = None,
    ) -> None:
        """Append shared folder, flag, attachment, and date filters uniformly."""
        if folder_path:
            where_clauses.append("m.folder_path = ?")
            params.append(folder_path)
        if filter_type == "unread":
            where_clauses.append("m.is_read = 0")
        elif filter_type == "flagged":
            where_clauses.append("m.is_flagged = 1")
        elif filter_type == "has_attachments":
            where_clauses.append("m.has_attachments = 1")
        if has_attachment is True:
            where_clauses.append("m.has_attachments = 1")
        elif has_attachment is False:
            where_clauses.append("m.has_attachments = 0")
        if date_from:
            where_clauses.append("m.timestamp >= ?")
            params.append(date_from)
        if date_to:
            where_clauses.append("m.timestamp <= ?")
            params.append(date_to)

    @staticmethod
    def _normalize_message_rows(rows: List[sqlite3.Row]) -> List[Dict[str, Any]]:
        result = [dict(row) for row in rows]
        for r in result:
            r["has_attachments"] = bool(r["has_attachments"])
            r["is_read"] = bool(r["is_read"])
            r["is_flagged"] = bool(r["is_flagged"])
        return result

    def query_messages(
        self,
        pst_path: str,
        folder_path: Optional[str] = None,
        filter_type: str = "all",
        sort_by: str = "timestamp",
        sort_dir: str = "DESC",
        search_query: Optional[str] = None,
        offset: int = 0,
        limit: int = 50
    ) -> Tuple[List[Dict[str, Any]], int]:
        """Query indexed messages with filtering, smart multi-word full-text search, and sorting."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()

            valid_sort_cols = {
                "timestamp": "m.timestamp",
                "subject": "m.subject COLLATE NOCASE",
                "sender_name": "m.sender_name COLLATE NOCASE",
                "size": "m.num_attachments"
            }
            order_col = valid_sort_cols.get(sort_by, "m.timestamp")
            order_dir = "ASC" if sort_dir.upper() == "ASC" else "DESC"

            # If a search query is given, execute multi-strategy search
            if search_query and search_query.strip():
                clean_fts_and = self._build_smart_fts_query(search_query, mode="and")
                clean_fts_or = self._build_smart_fts_query(search_query, mode="or")

                # Try Tier 1: Smart AND FTS, then Tier 2: Smart OR FTS
                for fts_attempt, is_or in [(clean_fts_and, False), (clean_fts_or, True)]:
                    if not fts_attempt:
                        continue

                    where_clauses = ["+m.pst_path = ?"]
                    params: List[Any] = [fts_attempt, pst_path]
                    self._append_message_filters(where_clauses, params, folder_path=folder_path, filter_type=filter_type)

                    where_sql = " AND ".join(where_clauses)
                    try:
                        count_sql = f"""
                        SELECT COUNT(*) as cnt
                        FROM (SELECT rowid as fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                        JOIN messages m ON m.id = f.fts_id
                        WHERE {where_sql}
                        """
                        cur.execute(count_sql, params)
                        total_count = cur.fetchone()["cnt"]

                        if total_count > 0 or not is_or:
                            query_sql = f"""
                            SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                                   m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                                   m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
                            FROM (SELECT rowid as fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                            JOIN messages m ON m.id = f.fts_id
                            WHERE {where_sql}
                            ORDER BY {order_col} {order_dir}
                            LIMIT ? OFFSET ?
                            """
                            query_params = list(params)
                            query_params.extend([limit, offset])
                            cur.execute(query_sql, query_params)
                            rows = self._normalize_message_rows(cur.fetchall())

                            if rows or not is_or:
                                return rows, total_count
                    except Exception as e:
                        logger.debug(f"FTS query attempt error: {e}")

                # Tier 3 Fallback: SQL Substring LIKE search
                where_clauses = ["m.pst_path = ?"]
                params = [pst_path]
                self._append_message_filters(where_clauses, params, folder_path=folder_path, filter_type=filter_type)

                like_pattern = f"%{search_query.strip()}%"
                where_clauses.append("(m.subject LIKE ? OR m.sender_name LIKE ? OR m.sender_email LIKE ? OR m.to_display LIKE ? OR m.snippet LIKE ?)")
                params.extend([like_pattern, like_pattern, like_pattern, like_pattern, like_pattern])

                where_sql = " AND ".join(where_clauses)
                cur.execute(f"SELECT COUNT(*) as cnt FROM messages m WHERE {where_sql}", params)
                total_count = cur.fetchone()["cnt"]

                query_sql = f"""
                SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                       m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                       m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
                FROM messages m
                WHERE {where_sql}
                ORDER BY {order_col} {order_dir}
                LIMIT ? OFFSET ?
                """
                params.extend([limit, offset])
                cur.execute(query_sql, params)
                return self._normalize_message_rows(cur.fetchall()), total_count

            # Standard non-search browse query
            where_clauses = ["m.pst_path = ?"]
            params = [pst_path]
            self._append_message_filters(where_clauses, params, folder_path=folder_path, filter_type=filter_type)

            where_sql = " AND ".join(where_clauses)
            cur.execute(f"SELECT COUNT(*) as cnt FROM messages m WHERE {where_sql}", params)
            total_count = cur.fetchone()["cnt"]

            query_sql = f"""
            SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                   m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                   m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged
            FROM messages m
            WHERE {where_sql}
            ORDER BY {order_col} {order_dir}
            LIMIT ? OFFSET ?
            """
            params.extend([limit, offset])
            cur.execute(query_sql, params)
            return self._normalize_message_rows(cur.fetchall()), total_count
        finally:
            conn.close()

    def global_search(
        self,
        pst_path: str,
        query: str,
        folder_path: Optional[str] = None,
        has_attachment: Optional[bool] = None,
        date_from: Optional[int] = None,
        date_to: Optional[int] = None,
        offset: int = 0,
        limit: int = 50
    ) -> Tuple[List[Dict[str, Any]], int]:
        """High performance global search across entire PST archive with smart multi-word matching."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()

            clean_fts_and = self._build_smart_fts_query(query, mode="and")
            clean_fts_or = self._build_smart_fts_query(query, mode="or")

            for fts_attempt, is_or in [(clean_fts_and, False), (clean_fts_or, True)]:
                if not fts_attempt:
                    continue

                where_clauses = ["+m.pst_path = ?"]
                params: List[Any] = [fts_attempt, pst_path]
                self._append_message_filters(
                    where_clauses,
                    params,
                    folder_path=folder_path,
                    has_attachment=has_attachment,
                    date_from=date_from,
                    date_to=date_to,
                )

                where_sql = " AND ".join(where_clauses)

                try:
                    count_sql = f"""
                    SELECT COUNT(*) as cnt
                    FROM (SELECT rowid as fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                    JOIN messages m ON m.id = f.fts_id
                    WHERE {where_sql}
                    """
                    cur.execute(count_sql, params)
                    total_count = cur.fetchone()["cnt"]

                    if total_count > 0 or not is_or:
                        query_sql = f"""
                        SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                               m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                               m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged,
                               m.subject as match_subject,
                               m.snippet as match_snippet
                        FROM (SELECT rowid as fts_id FROM messages_fts WHERE messages_fts MATCH ?) f
                        JOIN messages m ON m.id = f.fts_id
                        WHERE {where_sql}
                        ORDER BY m.timestamp DESC
                        LIMIT ? OFFSET ?
                        """
                        query_params = list(params)
                        query_params.extend([limit, offset])

                        cur.execute(query_sql, query_params)
                        rows = self._normalize_message_rows(cur.fetchall())

                        if rows or not is_or:
                            return rows, total_count
                except Exception as e:
                    logger.debug(f"FTS global search attempt error: {e}")

            # Tier 3 Fallback: SQL Substring LIKE search
            where_clauses = ["m.pst_path = ?"]
            params = [pst_path]
            self._append_message_filters(
                where_clauses,
                params,
                folder_path=folder_path,
                has_attachment=has_attachment,
                date_from=date_from,
                date_to=date_to,
            )

            like_pattern = f"%{query.strip()}%"
            where_clauses.append("(m.subject LIKE ? OR m.sender_name LIKE ? OR m.sender_email LIKE ? OR m.to_display LIKE ? OR m.snippet LIKE ?)")
            params.extend([like_pattern, like_pattern, like_pattern, like_pattern, like_pattern])

            where_sql = " AND ".join(where_clauses)
            cur.execute(f"SELECT COUNT(*) as cnt FROM messages m WHERE {where_sql}", params)
            total_count = cur.fetchone()["cnt"]

            query_sql = f"""
            SELECT m.id, m.pst_path, m.folder_path, m.msg_index, m.subject, m.sender_name,
                   m.sender_email, m.to_display, m.cc_display, m.date_str, m.timestamp,
                   m.has_attachments, m.num_attachments, m.snippet, m.is_read, m.is_flagged,
                   m.subject as match_subject,
                   m.snippet as match_snippet
            FROM messages m
            WHERE {where_sql}
            ORDER BY m.timestamp DESC
            LIMIT ? OFFSET ?
            """
            params.extend([limit, offset])
            cur.execute(query_sql, params)
            return self._normalize_message_rows(cur.fetchall()), total_count
        finally:
            conn.close()

    def query_attachments(
        self,
        pst_path: str,
        query: Optional[str] = None,
        extension: Optional[str] = None,
        file_type: Optional[str] = None,
        folder_path: Optional[str] = None,
        offset: int = 0,
        limit: int = 50
    ) -> Tuple[List[Dict[str, Any]], int]:
        """Query attachments across the entire PST."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()

            where_clauses = ["pst_path = ?"]
            params: List[Any] = [pst_path]

            if folder_path:
                where_clauses.append("folder_path = ?")
                params.append(folder_path)

            if query and query.strip():
                where_clauses.append("(filename LIKE ? OR subject LIKE ? OR sender_name LIKE ?)")
                q_like = f"%{query.strip()}%"
                params.extend([q_like, q_like, q_like])

            if extension:
                where_clauses.append("extension = ?")
                params.append(extension.lower().strip("."))

            if file_type == "image":
                where_clauses.append("is_image = 1")
            elif file_type == "pdf":
                where_clauses.append("is_pdf = 1")
            elif file_type == "document":
                where_clauses.append("extension IN ('doc', 'docx', 'rtf', 'txt', 'odt', 'pdf')")
            elif file_type == "spreadsheet":
                where_clauses.append("extension IN ('xls', 'xlsx', 'csv', 'ods')")
            elif file_type == "presentation":
                where_clauses.append("extension IN ('ppt', 'pptx', 'odp')")
            elif file_type == "archive":
                where_clauses.append("extension IN ('zip', 'rar', '7z', 'tar', 'gz', 'bz2')")

            where_sql = " AND ".join(where_clauses)

            cur.execute(f"SELECT COUNT(*) as cnt FROM attachments WHERE {where_sql}", params)
            total_count = cur.fetchone()["cnt"]

            query_sql = f"""
            SELECT id, pst_path, folder_path, msg_index, att_index, filename, size, formatted_size,
                   mime, extension, is_image, is_pdf, subject, sender_name, date_str, timestamp
            FROM attachments
            WHERE {where_sql}
            ORDER BY timestamp DESC
            LIMIT ? OFFSET ?
            """
            params.extend([limit, offset])

            cur.execute(query_sql, params)
            rows = [dict(row) for row in cur.fetchall()]

            for r in rows:
                r["is_image"] = bool(r["is_image"])
                r["is_pdf"] = bool(r["is_pdf"])
                encoded_folder = urllib.parse.quote(r["folder_path"], safe="")
                r["download_url"] = f"/api/attachment?folder_path={encoded_folder}&msg_index={r['msg_index']}&att_index={r['att_index']}"
                r["preview_url"] = f"/api/attachment?folder_path={encoded_folder}&msg_index={r['msg_index']}&att_index={r['att_index']}&inline=1"

            return rows, total_count
        finally:
            conn.close()

    def toggle_flag(self, pst_path: str, folder_path: str, msg_index: int, is_flagged: bool):
        conn = self._get_connection()
        try:
            conn.execute("""
            UPDATE messages SET is_flagged = ?
            WHERE pst_path = ? AND folder_path = ? AND msg_index = ?;
            """, (1 if is_flagged else 0, pst_path, folder_path, msg_index))
            conn.commit()
        finally:
            conn.close()

    def toggle_read(self, pst_path: str, folder_path: str, msg_index: int, is_read: bool):
        conn = self._get_connection()
        try:
            conn.execute("""
            UPDATE messages SET is_read = ?
            WHERE pst_path = ? AND folder_path = ? AND msg_index = ?;
            """, (1 if is_read else 0, pst_path, folder_path, msg_index))
            conn.commit()
        finally:
            conn.close()

    def is_pst_indexed(self, pst_path: str) -> bool:
        """Return True if pst_meta marks this PST complete or folders are already indexed."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()
            cur.execute("SELECT status FROM pst_meta WHERE pst_path = ?", (pst_path,))
            row = cur.fetchone()
            if row and row["status"] == "complete":
                return True
            cur.execute("SELECT 1 FROM folders WHERE pst_path = ? LIMIT 1", (pst_path,))
            return cur.fetchone() is not None
        finally:
            conn.close()

    def get_folder_tree(self, pst_path: str) -> List[Dict[str, Any]]:
        """Reconstruct hierarchical folder tree with live message counts from SQLite."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()
            cur.execute("""
            SELECT folder_path, name, folder_type, message_count, subfolder_count, parent_path
            FROM folders
            WHERE pst_path = ?
            ORDER BY id ASC
            """, (pst_path,))
            folder_rows = cur.fetchall()
            if not folder_rows:
                return []

            cur.execute("""
            SELECT folder_path, COUNT(*) as cnt
            FROM messages
            WHERE pst_path = ?
            GROUP BY folder_path
            """, (pst_path,))
            live_counts = {r["folder_path"]: r["cnt"] for r in cur.fetchall()}

            nodes_by_path: Dict[str, Dict[str, Any]] = {}
            ordered_nodes: List[Dict[str, Any]] = []
            for r in folder_rows:
                fp = r["folder_path"]
                node = {
                    "name": r["name"],
                    "path": fp,
                    "type": r["folder_type"] or PSTParser._detect_folder_type(r["name"]),
                    "message_count": live_counts.get(fp, r["message_count"] or 0),
                    "subfolder_count": r["subfolder_count"] or 0,
                    "children": [],
                }
                nodes_by_path[fp] = node
                ordered_nodes.append(node)

            roots: List[Dict[str, Any]] = []
            for node in ordered_nodes:
                fp = node["path"]
                parent_path = fp.rsplit("/", 1)[0] if "/" in fp else ""
                if parent_path and parent_path in nodes_by_path:
                    nodes_by_path[parent_path]["children"].append(node)
                else:
                    roots.append(node)

            for node in ordered_nodes:
                if node["children"]:
                    node["subfolder_count"] = len(node["children"])

            return roots
        finally:
            conn.close()

    def find_folder_by_type(self, pst_path: str, folder_type: str, default_path: str) -> str:
        """Find best matching folder path by folder_type (e.g., 'calendar', 'contacts') in SQLite."""
        conn = self._get_connection()
        try:
            cur = conn.cursor()
            cur.execute("""
            SELECT folder_path, name, message_count
            FROM folders
            WHERE pst_path = ? AND (folder_type = ? OR LOWER(name) LIKE ?)
            ORDER BY CASE WHEN LOWER(name) = ? THEN 0 ELSE 1 END, message_count DESC
            LIMIT 1
            """, (pst_path, folder_type, f"%{folder_type}%", folder_type))
            row = cur.fetchone()
            return row["folder_path"] if row else default_path
        finally:
            conn.close()

    def get_stats(self, pst_path: str) -> Dict[str, Any]:
        conn = self._get_connection()
        try:
            cur = conn.cursor()

            cur.execute("SELECT * FROM pst_meta WHERE pst_path = ?", (pst_path,))
            meta = cur.fetchone()

            cur.execute("SELECT COUNT(*) as count FROM messages WHERE pst_path = ?", (pst_path,))
            indexed_count = cur.fetchone()["count"]

            cur.execute("SELECT COUNT(*) as count FROM attachments WHERE pst_path = ?", (pst_path,))
            att_count = cur.fetchone()["count"]

            cur.execute("SELECT COUNT(*) as count FROM folders WHERE pst_path = ?", (pst_path,))
            folder_count = cur.fetchone()["count"]

            return {
                "pst_path": pst_path,
                "file_size": meta["file_size"] if meta else 0,
                "total_messages": meta["total_messages"] if meta else indexed_count,
                "indexed_messages": indexed_count,
                "total_attachments": att_count,
                "total_folders": folder_count,
                "status": meta["status"] if meta else ("complete" if indexed_count > 0 else "idle"),
                "progress": self.progress
            }
        finally:
            conn.close()

    @staticmethod
    def _build_smart_fts_query(query: str, mode: str = "and") -> str:
        """Build advanced multi-word FTS5 query with word stemming, prefix wildcards, and phrase handling."""
        if not query:
            return ""
        cleaned = re.sub(r'[^\w\s@\.\-:]', ' ', query).strip()
        words = cleaned.split()
        if not words:
            return ""

        term_groups = []
        for w in words:
            w_clean = w.strip()
            w_lower = w_clean.lower()
            if not w_lower:
                continue

            variants = {w_clean}
            # English stemming & inflections: plurals, verb endings
            if len(w_lower) >= 3:
                if w_lower.endswith("ies") and len(w_lower) > 4:
                    variants.add(w_clean[:-3] + "y")
                elif w_lower.endswith("es") and len(w_lower) > 4:
                    variants.add(w_clean[:-2])
                    variants.add(w_clean[:-1])
                elif w_lower.endswith("s") and not w_lower.endswith("ss"):
                    variants.add(w_clean[:-1])
                elif w_lower.endswith("ing") and len(w_lower) > 5:
                    variants.add(w_clean[:-3])
                elif w_lower.endswith("ed") and len(w_lower) > 4:
                    variants.add(w_clean[:-2])
                    variants.add(w_clean[:-1])

            if len(variants) == 1:
                term_groups.append(f'"{w_clean}"*')
            else:
                group_str = " OR ".join(f'"{v}"*' for v in variants)
                term_groups.append(f"({group_str})")

        delimiter = " AND " if mode == "and" else " OR "
        return delimiter.join(term_groups)

    @staticmethod
    def _sanitize_fts_query(query: str) -> str:
        """Legacy compatibility wrapper."""
        return PSTIndexer._build_smart_fts_query(query, mode="and")
