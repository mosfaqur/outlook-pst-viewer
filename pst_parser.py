"""
pst_parser.py - Safe, high-performance PST extractor for Outlook PST files.
Uses pypff, compressed_rtf, striprtf, and standard Python email libraries.
"""

import io
import os
import re
import html
import email
import zipfile
import urllib.parse
from email import policy
from email.message import EmailMessage
from email.utils import formatdate, getaddresses
import datetime
import threading
import mimetypes
import logging
from typing import Dict, List, Optional, Any, Tuple
import pypff
import compressed_rtf
from striprtf.striprtf import rtf_to_text
from bs4 import BeautifulSoup

logger = logging.getLogger(__name__)

# Known MAPI Property Tags
PR_SUBJECT = 0x0037
PR_SENT_REPRESENTING_NAME = 0x0042
PR_CONVERSATION_TOPIC = 0x0070
PR_SENDER_NAME = 0x0c1a
PR_SENDER_EMAIL_ADDRESS = 0x0c1f
PR_DISPLAY_BCC = 0x0e02
PR_DISPLAY_CC = 0x0e03
PR_DISPLAY_TO = 0x0e04
PR_FOLDER_NAME = 0x0e05
PR_MESSAGE_DELIVERY_TIME = 0x0e06
PR_FLAGS = 0x0e07
PR_MESSAGE_SIZE = 0x0e08
PR_INTERNET_MESSAGE_ID = 0x1035
PR_BODY = 0x1000
PR_RTF_COMPRESSED = 0x1009
PR_BODY_HTML = 0x1013
PR_ATTACH_DATA_BIN = 0x3701
PR_ATTACH_FILENAME = 0x3704
PR_ATTACH_METHOD = 0x3705
PR_ATTACH_LONG_FILENAME = 0x3707
PR_ATTACH_MIME_TAG = 0x370e
PR_ATTACH_CONTENT_ID = 0x3712
PR_ATTACH_FLAGS = 0x3716
PR_DISPLAY_NAME = 0x3001
PR_CONTACT_COMPANY_NAME = 0x3a16
PR_CONTACT_BUSINESS_TELEPHONE_NUMBER = 0x3a08
PR_CONTACT_HOME_TELEPHONE_NUMBER = 0x3a09
PR_CONTACT_MOBILE_TELEPHONE_NUMBER = 0x3a1c
PR_CONTACT_JOB_TITLE = 0x3a17
PR_CONTACT_DEPARTMENT_NAME = 0x3a18
PR_LOCATION = 0x8016
PR_RECURRENCE_PATTERN = 0x8017
PR_TIMEZONE_STRING = 0x801f
PR_ONLINE_MEETING_LOCATION = 0x8085


class PSTParser:
    """Thread-safe manager for opening and reading from a PST file."""

    def __init__(self, pst_path: str):
        self.pst_path = os.path.abspath(pst_path)
        self.lock = threading.RLock()
        self._pst: Optional[pypff.file] = None
        self._folder_cache: Dict[str, Any] = {}
        self._folder_tree_cache: Optional[List[Dict[str, Any]]] = None
        self._email_directory_cache: Dict[str, str] = {}

    def open(self):
        with self.lock:
            if self._pst is None:
                if not os.path.exists(self.pst_path):
                    raise FileNotFoundError(f"PST file not found: {self.pst_path}")
                pst = pypff.file()
                pst.open(self.pst_path)
                self._pst = pst
                self._build_folder_cache()

    def close(self):
        with self.lock:
            if self._pst is not None:
                try:
                    self._pst.close()
                except Exception as e:
                    logger.warning(f"Error closing PST file: {e}")
                self._pst = None
                self._folder_cache.clear()
                self._folder_tree_cache = None
                self._email_directory_cache.clear()

    def is_open(self) -> bool:
        return self._pst is not None

    def _ensure_open(self):
        if self._pst is None:
            self.open()

    def _build_folder_cache(self):
        """Build path to folder mapping."""
        self._folder_cache = {}
        if not self._pst:
            return
        root = self._pst.get_root_folder()
        if not root:
            return

        def _traverse(folder, current_path: str):
            folder_name = folder.get_name() or "Root"
            path = f"{current_path}/{folder_name}" if current_path else folder_name
            self._folder_cache[path] = folder

            for i in range(folder.get_number_of_sub_folders()):
                try:
                    sub = folder.get_sub_folder(i)
                    _traverse(sub, path)
                except Exception as e:
                    logger.debug(f"Error traversing subfolder {i} of {path}: {e}")

        for i in range(root.get_number_of_sub_folders()):
            try:
                sub = root.get_sub_folder(i)
                _traverse(sub, "")
            except Exception as e:
                logger.debug(f"Error getting top subfolder {i}: {e}")

    def get_folder_by_path(self, path: str):
        self._ensure_open()
        with self.lock:
            if path in self._folder_cache:
                return self._folder_cache[path]
            clean_path = path.strip("/")
            for k, v in self._folder_cache.items():
                if k.strip("/") == clean_path:
                    return v
            return None

    def get_folder_tree(self) -> List[Dict[str, Any]]:
        self._ensure_open()
        with self.lock:
            if self._folder_tree_cache:
                return self._folder_tree_cache

            root = self._pst.get_root_folder()
            tree = []

            def _build_node(folder, parent_path: str = "") -> Optional[Dict[str, Any]]:
                name = folder.get_name() or "Root"
                path = f"{parent_path}/{name}" if parent_path else name
                
                msg_count = 0
                sub_count = 0
                try:
                    msg_count = folder.get_number_of_sub_messages()
                except Exception:
                    pass
                try:
                    sub_count = folder.get_number_of_sub_folders()
                except Exception:
                    pass

                folder_type = self._detect_folder_type(name)

                node = {
                    "name": name,
                    "path": path,
                    "type": folder_type,
                    "message_count": msg_count,
                    "subfolder_count": sub_count,
                    "children": []
                }

                for i in range(sub_count):
                    try:
                        sub = folder.get_sub_folder(i)
                        sub_node = _build_node(sub, path)
                        if sub_node:
                            node["children"].append(sub_node)
                    except Exception as e:
                        logger.debug(f"Error reading subfolder {i} of {path}: {e}")

                return node

            for i in range(root.get_number_of_sub_folders()):
                try:
                    sub = root.get_sub_folder(i)
                    node = _build_node(sub, "")
                    if node:
                        tree.append(node)
                except Exception as e:
                    logger.debug(f"Error building root child {i}: {e}")

            self._folder_tree_cache = tree
            return tree

    @staticmethod
    def _detect_folder_type(name: str) -> str:
        ln = (name or "").lower()
        if "inbox" in ln:
            return "inbox"
        elif "sent" in ln:
            return "sent"
        elif "draft" in ln:
            return "drafts"
        elif "delete" in ln or "trash" in ln:
            return "deleted"
        elif "junk" in ln or "spam" in ln:
            return "junk"
        elif "archive" in ln:
            return "archive"
        elif "calendar" in ln:
            return "calendar"
        elif "contact" in ln or "recipient" in ln:
            return "contacts"
        elif "task" in ln:
            return "tasks"
        elif "note" in ln:
            return "notes"
        elif "sync" in ln:
            return "sync"
        return "folder"

    def get_messages_summary_in_folder(
        self, folder_path: str, offset: int = 0, limit: int = 50
    ) -> Tuple[List[Dict[str, Any]], int]:
        """Fetch message summaries directly from PST folder without full indexing."""
        self._ensure_open()
        with self.lock:
            folder = self.get_folder_by_path(folder_path)
            if not folder:
                return [], 0

            total_msgs = 0
            try:
                total_msgs = folder.get_number_of_sub_messages()
            except Exception:
                return [], 0

            messages = []
            start = max(0, offset)
            end = min(total_msgs, start + limit)

            for i in range(start, end):
                try:
                    msg = folder.get_sub_message(i)
                    summary = self._extract_message_summary(msg, folder_path, i)
                    messages.append(summary)
                except Exception as e:
                    logger.debug(f"Error extracting summary for msg {i} in {folder_path}: {e}")
                    messages.append({
                        "msg_index": i,
                        "folder_path": folder_path,
                        "subject": f"(Error loading message {i})",
                        "sender_name": "Unknown",
                        "sender_email": "",
                        "date_str": "",
                        "timestamp": 0,
                        "has_attachments": False,
                        "num_attachments": 0,
                        "snippet": "",
                        "is_read": True,
                        "is_flagged": False
                    })

            return messages, total_msgs

    def _extract_message_summary(self, msg, folder_path: str, msg_index: int) -> Dict[str, Any]:
        """Extract lightweight metadata for list rendering."""
        subject = ""
        try:
            subject = msg.get_subject() or ""
        except Exception:
            pass

        sender_name = ""
        sender_email = ""
        try:
            sender_name = msg.get_sender_name() or ""
        except Exception:
            pass

        headers = None
        try:
            headers = msg.get_transport_headers()
        except Exception:
            pass

        dt = None
        try:
            dt = msg.get_delivery_time() or msg.get_client_submit_time() or msg.get_creation_time()
        except Exception:
            pass

        to_display = ""
        cc_display = ""

        # MAPI record set properties
        record_props = self._get_record_properties(msg)
        if not sender_name and PR_SENT_REPRESENTING_NAME in record_props:
            sender_name = str(record_props[PR_SENT_REPRESENTING_NAME])
        if not sender_name and PR_SENDER_NAME in record_props:
            sender_name = str(record_props[PR_SENDER_NAME])
        if not sender_email and PR_SENDER_EMAIL_ADDRESS in record_props:
            s_em = str(record_props[PR_SENDER_EMAIL_ADDRESS])
            if "@" in s_em:
                sender_email = s_em
        if not to_display and PR_DISPLAY_TO in record_props:
            to_display = str(record_props[PR_DISPLAY_TO])
        if not cc_display and PR_DISPLAY_CC in record_props:
            cc_display = str(record_props[PR_DISPLAY_CC])

        # If headers exist, parse email addresses accurately
        if headers:
            try:
                parsed_headers = email.message_from_string(headers, policy=policy.default)
                from_hdr = parsed_headers.get_all("From", [])
                if from_hdr:
                    parsed_from = getaddresses([str(h) for h in from_hdr])
                    if parsed_from and parsed_from[0]:
                        h_name, h_email = parsed_from[0]
                        if h_name:
                            sender_name = h_name
                        if h_email and "@" in h_email:
                            sender_email = h_email

                to_hdr = parsed_headers.get_all("To", [])
                if to_hdr:
                    parsed_to = getaddresses([str(h) for h in to_hdr])
                    if parsed_to:
                        to_display = "; ".join(f'{n} <{e}>' if n and e else (e or n) for n, e in parsed_to if n or e)

                cc_hdr = parsed_headers.get_all("Cc", [])
                if cc_hdr:
                    parsed_cc = getaddresses([str(h) for h in cc_hdr])
                    if parsed_cc:
                        cc_display = "; ".join(f'{n} <{e}>' if n and e else (e or n) for n, e in parsed_cc if n or e)

                date_hdr = parsed_headers.get("Date")
                if not dt and date_hdr:
                    try:
                        parsed_dt = email.utils.parsedate_to_datetime(date_hdr)
                        if parsed_dt:
                            dt = parsed_dt
                    except Exception:
                        pass
            except Exception:
                pass

        # Check other MAPI properties for SMTP sender email (0x5d0a, 0x5d0b, 0x3ffa)
        if not sender_email or "@" not in sender_email:
            for tag in (0x5d0a, 0x5d0b, 0x3ffa, 0x5d01, 0x5d02):
                if tag in record_props and isinstance(record_props[tag], str) and "@" in record_props[tag]:
                    sender_email = record_props[tag]
                    break

        num_attachments = 0
        try:
            num_attachments = msg.get_number_of_attachments() or 0
        except Exception:
            num_attachments = 0

        date_str = ""
        timestamp = 0
        if dt:
            try:
                if isinstance(dt, datetime.datetime):
                    timestamp = int(dt.timestamp())
                    date_str = dt.isoformat()
                elif isinstance(dt, (int, float)):
                    timestamp = int(dt)
                    date_str = datetime.datetime.fromtimestamp(dt).isoformat()
            except Exception:
                pass

        snippet = ""
        try:
            plain = msg.get_plain_text_body()
            if plain:
                text = plain.decode("utf-8", errors="replace") if isinstance(plain, bytes) else str(plain)
                snippet = " ".join(text.split())[:160]
        except Exception:
            pass

        if not snippet:
            try:
                raw_html = msg.get_html_body()
                if raw_html:
                    html_str = self._decode_bytes(raw_html)
                    soup = BeautifulSoup(html_str, "html.parser")
                    snippet = " ".join(soup.get_text().split())[:160]
            except Exception:
                pass

        if not snippet and not subject:
            subject = "(No Subject)"

        return {
            "msg_index": msg_index,
            "folder_path": folder_path,
            "subject": subject or "(No Subject)",
            "sender_name": sender_name or "Unknown",
            "sender_email": sender_email or "",
            "to_display": to_display or "",
            "cc_display": cc_display or "",
            "date_str": date_str,
            "timestamp": timestamp,
            "has_attachments": num_attachments > 0,
            "num_attachments": num_attachments,
            "snippet": snippet,
            "is_read": True,
            "is_flagged": False
        }

    def get_message_detail(
        self,
        folder_path: str,
        msg_index: int,
        public_folder_path: Optional[str] = None,
        public_msg_index: Optional[int] = None,
    ) -> Optional[Dict[str, Any]]:
        """Extract complete details of a message, including HTML/plain body, recipients, and attachments."""
        self._ensure_open()
        url_folder = public_folder_path if public_folder_path is not None else folder_path
        url_msg_index = public_msg_index if public_msg_index is not None else msg_index
        with self.lock:
            folder = self.get_folder_by_path(folder_path)
            if not folder:
                return None

            try:
                msg = folder.get_sub_message(msg_index)
            except Exception as e:
                logger.error(f"Failed to get message {msg_index} from {folder_path}: {e}")
                return None

            summary = self._extract_message_summary(msg, folder_path, msg_index)
            record_props = self._get_record_properties(msg)

            # Extract recipients from Transport Headers first (highest accuracy)
            recipients = []
            transport_headers = ""
            try:
                transport_headers = msg.get_transport_headers() or ""
            except Exception:
                pass

            if transport_headers:
                try:
                    parsed_headers = email.message_from_string(transport_headers, policy=policy.default)
                    for r_type, header_field in (("to", "To"), ("cc", "Cc"), ("bcc", "Bcc")):
                        raw_hdrs = parsed_headers.get_all(header_field, [])
                        if raw_hdrs:
                            parsed_list = getaddresses([str(h) for h in raw_hdrs])
                            for name, email_addr in parsed_list:
                                if name or email_addr:
                                    recipients.append({
                                        "name": name or email_addr,
                                        "email": email_addr or "",
                                        "type": r_type
                                    })
                except Exception as e:
                    logger.debug(f"Error parsing recipients from transport headers: {e}")

            # If no recipients extracted from headers, inspect pypff recipient objects
            if not recipients:
                num_recips = 0
                try:
                    num_recips = msg.get_number_of_recipients() or 0
                except Exception:
                    num_recips = 0

                for r in range(num_recips):
                    try:
                        recip = msg.get_recipient(r)
                        r_name = getattr(recip, "get_name", lambda: None)() or ""
                        r_email = getattr(recip, "get_email_address", lambda: None)() or ""
                        r_type = getattr(recip, "get_type", lambda: None)() or 1
                        
                        # Clean EX address if not SMTP
                        if "@" not in r_email and "/o=" in r_email.lower():
                            r_email = self._lookup_email_for_name(r_name)

                        recipients.append({
                            "name": r_name or r_email,
                            "email": r_email if "@" in r_email else "",
                            "type": "to" if r_type == 1 else ("cc" if r_type == 2 else "bcc")
                        })
                    except Exception as e:
                        logger.debug(f"Error parsing recipient {r}: {e}")

            # If still empty, parse from display strings (PR_DISPLAY_TO / PR_DISPLAY_CC)
            if not recipients:
                if summary["to_display"]:
                    for part in summary["to_display"].split(";"):
                        part = part.strip()
                        if part:
                            r_info = self._parse_recipient_string(part, "to")
                            recipients.append(r_info)
                if summary["cc_display"]:
                    for part in summary["cc_display"].split(";"):
                        part = part.strip()
                        if part:
                            r_info = self._parse_recipient_string(part, "cc")
                            recipients.append(r_info)

            # Resolve any missing email addresses in recipients
            for r in recipients:
                if not r.get("email") and r.get("name"):
                    found_email = self._lookup_email_for_name(r["name"])
                    if found_email:
                        r["email"] = found_email

            # Also resolve sender_email if missing or Exchange DN
            if not summary.get("sender_email") or "@" not in summary.get("sender_email"):
                found_sender_email = self._lookup_email_for_name(summary["sender_name"])
                if found_sender_email:
                    summary["sender_email"] = found_sender_email

            # Extract Attachments metadata
            attachments = []
            num_attach = 0
            try:
                num_attach = msg.get_number_of_attachments() or 0
            except Exception:
                num_attach = 0

            for a in range(num_attach):
                try:
                    att = msg.get_attachment(a)
                    att_info = self._get_attachment_info(att, url_folder, url_msg_index, a)
                    attachments.append(att_info)
                except Exception as e:
                    logger.debug(f"Error extracting attachment {a}: {e}")

            # Extract Body: HTML -> RTF -> Plain text fallback
            body_html, body_text, body_type = self._extract_body(msg, record_props, attachments)

            # Rewrite cid: references to attachment endpoints
            if body_html and attachments:
                body_html = self._rewrite_inline_cids(body_html, attachments, url_folder, url_msg_index)

            appointment_data = self._extract_appointment_info(msg, record_props)
            contact_data = self._extract_contact_info(msg, record_props)

            return {
                **summary,
                "recipients": recipients,
                "transport_headers": transport_headers,
                "attachments": attachments,
                "body_html": body_html,
                "body_text": body_text,
                "body_type": body_type,
                "appointment": appointment_data,
                "contact": contact_data,
                "raw_properties": {k: str(v) for k, v in record_props.items() if len(str(v)) < 200}
            }

    def _parse_recipient_string(self, text: str, r_type: str) -> Dict[str, str]:
        """Parse 'Name <email@domain.com>' or 'Name' or 'email@domain.com'."""
        text = text.strip()
        if not text:
            return {"name": "", "email": "", "type": r_type}

        if "@" in text or "<" in text:
            parsed = getaddresses([text])
            if parsed and parsed[0]:
                name, email_addr = parsed[0]
                if not email_addr and "@" in name:
                    email_addr = name
                    name = ""
                if not email_addr and name:
                    email_addr = self._lookup_email_for_name(name)
                return {
                    "name": name or email_addr or text,
                    "email": email_addr or "",
                    "type": r_type
                }

        # Plain display name (e.g. 'Joon Min Low (Nokia)')
        resolved_email = self._lookup_email_for_name(text)
        return {
            "name": text,
            "email": resolved_email,
            "type": r_type
        }

    def _lookup_email_for_name(self, name: str) -> str:
        """Look up known SMTP email for a display name from SQLite cache or memory directory."""
        if not name:
            return ""
        name_clean = name.strip()
        if name_clean in self._email_directory_cache:
            return self._email_directory_cache[name_clean]

        import sqlite3
        db_path = os.environ.get("PST_DB_PATH", "/root/pst_index.db")
        if not os.path.exists(db_path):
            local_db = os.path.join(os.path.dirname(self.pst_path), "pst_index.db")
            if os.path.exists(local_db):
                db_path = local_db
        if os.path.exists(db_path):
            try:
                conn = sqlite3.connect(db_path, timeout=5.0)
                cur = conn.cursor()
                
                # 1. Exact match on sender_name
                cur.execute('SELECT sender_email FROM messages WHERE sender_name = ? AND sender_email LIKE "%@%" LIMIT 1', (name_clean,))
                row = cur.fetchone()
                if row and row[0]:
                    self._email_directory_cache[name_clean] = row[0]
                    conn.close()
                    return row[0]

                # 2. Stripped name (remove '(Nokia)', '(EXT-Nokia)')
                clean_no_org = name_clean.replace('(Nokia)', '').replace('(EXT-Nokia)', '').strip()
                if clean_no_org and len(clean_no_org) >= 3:
                    cur.execute('SELECT sender_email FROM messages WHERE sender_name LIKE ? AND sender_email LIKE "%@%" LIMIT 1', (f'%{clean_no_org}%',))
                    row = cur.fetchone()
                    if row and row[0]:
                        self._email_directory_cache[name_clean] = row[0]
                        conn.close()
                        return row[0]

                    # 3. Match in Contacts folder
                    cur.execute('SELECT sender_email FROM messages WHERE folder_path LIKE "%Contacts%" AND subject LIKE ? AND sender_email LIKE "%@%" LIMIT 1', (f'%{clean_no_org}%',))
                    row = cur.fetchone()
                    if row and row[0]:
                        self._email_directory_cache[name_clean] = row[0]
                        conn.close()
                        return row[0]

                conn.close()
            except Exception:
                pass

        self._email_directory_cache[name_clean] = ""
        return ""

    def _extract_body(self, msg, record_props: Dict[int, Any], attachments: List[Dict[str, Any]]) -> Tuple[str, str, str]:
        """Extract body in order of preference: HTML -> Compressed RTF -> Plain text."""
        body_html = ""
        body_text = ""
        body_type = "none"

        # 1. Try HTML Body
        try:
            raw_html = msg.get_html_body()
            if raw_html:
                body_html = self._decode_bytes(raw_html)
                body_type = "html"
        except Exception as e:
            logger.debug(f"Error getting HTML body: {e}")

        # 2. Try Compressed RTF
        if not body_html:
            try:
                raw_rtf = msg.get_rtf_body()
                if raw_rtf:
                    try:
                        decomp = compressed_rtf.decompress(raw_rtf)
                        rtf_str = decomp.decode("cp1252", errors="replace")
                        if "{\\htmltag" in rtf_str or "\\fromhtml" in rtf_str:
                            extracted_html = self._extract_html_from_rtf(rtf_str)
                            if extracted_html:
                                body_html = extracted_html
                                body_type = "html"
                        if not body_html:
                            body_text = rtf_to_text(rtf_str)
                            body_type = "rtf"
                    except Exception as e:
                        logger.debug(f"RTF decompression error: {e}")
            except Exception as e:
                logger.debug(f"Error getting RTF body: {e}")

        # 3. Try Plain text
        if not body_html and not body_text:
            try:
                raw_text = msg.get_plain_text_body()
                if raw_text:
                    body_text = self._decode_bytes(raw_text) if isinstance(raw_text, bytes) else str(raw_text)
                    body_type = "text"
            except Exception as e:
                logger.debug(f"Error getting plain text body: {e}")

        if body_text and not body_html:
            escaped = html.escape(body_text)
            url_pattern = re.compile(r'(https?://[^\s<>"]+|www\.[^\s<>"]+)')
            linkified = url_pattern.sub(r'<a href="\1" target="_blank" rel="noopener noreferrer">\1</a>', escaped)
            body_html = f"<div style='font-family: -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif; font-size: 14px; line-height: 1.5; color: #323130; white-space: pre-wrap; word-wrap: break-word;'>{linkified}</div>"

        return body_html, body_text, body_type

    @staticmethod
    def _extract_html_from_rtf(rtf_str: str) -> Optional[str]:
        """Extract embedded HTML from encapsulated RTF string."""
        try:
            html_tags = re.findall(r'\\htmltag\d*\s*([^}\\]+)', rtf_str)
            if html_tags:
                return "".join(html_tags)
        except Exception:
            pass
        return None

    def _get_attachment_info(self, att, folder_path: str, msg_index: int, att_index: int) -> Dict[str, Any]:
        """Extract metadata for an attachment."""
        size = 0
        try:
            size = att.get_size() or 0
        except Exception:
            pass

        identifier = 0
        try:
            identifier = att.get_identifier() or att_index
        except Exception:
            identifier = att_index

        filename = None
        mime = None
        cid = None

        try:
            for r in range(att.get_number_of_record_sets()):
                rs = att.get_record_set(r)
                for e in range(rs.get_number_of_entries()):
                    entry = rs.get_entry(e)
                    etype = entry.get_entry_type()
                    try:
                        if etype in (PR_ATTACH_LONG_FILENAME, PR_ATTACH_FILENAME, PR_DISPLAY_NAME) and not filename:
                            val = entry.get_data_as_string()
                            if val:
                                filename = val
                        elif etype == PR_ATTACH_MIME_TAG:
                            mime = entry.get_data_as_string()
                        elif etype == PR_ATTACH_CONTENT_ID:
                            cid = entry.get_data_as_string()
                    except Exception:
                        pass
        except Exception as e:
            logger.debug(f"Error reading record sets for attachment {att_index}: {e}")

        if not filename:
            filename = f"attachment_{att_index + 1}"

        if not mime:
            guessed_mime, _ = mimetypes.guess_type(filename)
            mime = guessed_mime or "application/octet-stream"

        ext = os.path.splitext(filename)[1].lower().strip(".")
        is_image = mime.startswith("image/") or ext in ("png", "jpg", "jpeg", "gif", "webp", "bmp", "svg")
        is_pdf = mime == "application/pdf" or ext == "pdf"
        is_inline = bool(cid)

        encoded_folder = urllib.parse.quote(folder_path, safe="")
        return {
            "att_index": att_index,
            "identifier": identifier,
            "filename": filename,
            "size": size,
            "formatted_size": self._format_size(size),
            "mime": mime,
            "cid": cid,
            "extension": ext,
            "is_image": is_image,
            "is_pdf": is_pdf,
            "is_inline": is_inline,
            "download_url": f"/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={att_index}",
            "preview_url": f"/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={att_index}&inline=1"
        }

    def get_attachment_data(self, folder_path: str, msg_index: int, att_index: int) -> Tuple[Optional[bytes], str, str]:
        """Read attachment data bytes safely."""
        self._ensure_open()
        with self.lock:
            try:
                folder = self.get_folder_by_path(folder_path)
                if not folder:
                    return None, "", ""

                msg = folder.get_sub_message(msg_index)
                att = msg.get_attachment(att_index)
                att_info = self._get_attachment_info(att, folder_path, msg_index, att_index)

                size = att_info["size"]
                if size <= 0:
                    return b"", att_info["filename"], att_info["mime"]

                data = att.read_buffer(size)
                return data, att_info["filename"], att_info["mime"]
            except Exception as e:
                logger.warning(f"Error reading attachment {att_index} of {folder_path}[{msg_index}]: {e}")
                return None, "", ""

    def _rewrite_inline_cids(
        self, html_content: str, attachments: List[Dict[str, Any]], folder_path: str, msg_index: int
    ) -> str:
        """Replace cid:image001.png with /api/attachment?... endpoint URLs."""
        if not html_content or "cid:" not in html_content:
            return html_content

        encoded_folder = urllib.parse.quote(folder_path, safe="")
        for att in attachments:
            cid = att.get("cid")
            fname = att.get("filename")
            att_idx = att.get("att_index")
            url = f"/api/attachment?folder_path={encoded_folder}&msg_index={msg_index}&att_index={att_idx}&inline=1"

            if cid:
                clean_cid = cid.strip("<>")
                html_content = re.sub(
                    rf'src=[\'"]cid:<?{re.escape(clean_cid)}>?[\'"]',
                    f'src="{url}"',
                    html_content,
                    flags=re.IGNORECASE
                )
            if fname:
                html_content = re.sub(
                    rf'src=[\'"]cid:<?{re.escape(fname)}>?[\'"]',
                    f'src="{url}"',
                    html_content,
                    flags=re.IGNORECASE
                )

        return html_content

    def export_eml(self, folder_path: str, msg_index: int) -> Optional[bytes]:
        """Generate standard RFC822 .eml bytes for a message."""
        self._ensure_open()
        with self.lock:
            folder = self.get_folder_by_path(folder_path)
            if not folder:
                return None

            msg = folder.get_sub_message(msg_index)
            summary = self._extract_message_summary(msg, folder_path, msg_index)
            detail = self.get_message_detail(folder_path, msg_index)
            if not detail:
                return None

            eml = EmailMessage()
            eml["Subject"] = summary["subject"]
            eml["From"] = f'{summary["sender_name"]} <{summary["sender_email"]}>' if summary["sender_email"] else summary["sender_name"]
            eml["To"] = summary["to_display"]
            if summary["cc_display"]:
                eml["Cc"] = summary["cc_display"]

            if summary["timestamp"]:
                try:
                    dt = datetime.datetime.fromtimestamp(summary["timestamp"], datetime.timezone.utc)
                    eml["Date"] = formatdate(dt.timestamp())
                except Exception:
                    pass

            if detail["body_html"]:
                eml.set_content(detail["body_text"] or "Please view HTML version.")
                eml.add_alternative(detail["body_html"], subtype="html")
            else:
                eml.set_content(detail["body_text"] or "")

            for att_info in detail["attachments"]:
                try:
                    att_data, fname, mime = self.get_attachment_data(folder_path, msg_index, att_info["att_index"])
                    if att_data:
                        maintype, subtype = mime.split("/", 1) if "/" in mime else ("application", "octet-stream")
                        eml.add_attachment(
                            att_data,
                            maintype=maintype,
                            subtype=subtype,
                            filename=fname
                        )
                except Exception as e:
                    logger.debug(f"Error attaching {att_info['filename']} to EML: {e}")

            return eml.as_bytes()

    def get_all_attachments_zip(self, folder_path: str, msg_index: int) -> Optional[bytes]:
        """Bundle all attachments of a message into an in-memory .zip archive."""
        self._ensure_open()
        with self.lock:
            folder = self.get_folder_by_path(folder_path)
            if not folder:
                return None

            try:
                msg = folder.get_sub_message(msg_index)
                num_attach = msg.get_number_of_attachments() or 0
            except Exception as e:
                logger.warning(f"Error inspecting attachments for zip in {folder_path}[{msg_index}]: {e}")
                return None

            if num_attach <= 0:
                return None

            buf = io.BytesIO()
            used_names = set()
            written = 0
            with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
                for a in range(num_attach):
                    try:
                        att = msg.get_attachment(a)
                        att_info = self._get_attachment_info(att, folder_path, msg_index, a)
                        size = att_info["size"]
                        data = att.read_buffer(size) if size > 0 else b""
                        fname = os.path.basename(att_info["filename"]) or f"attachment_{a + 1}"
                        base, ext = os.path.splitext(fname)
                        candidate = fname
                        counter = 1
                        while candidate in used_names:
                            candidate = f"{base}_{counter}{ext}"
                            counter += 1
                        used_names.add(candidate)
                        zf.writestr(candidate, data or b"")
                        written += 1
                    except Exception as e:
                        logger.warning(f"Error zipping attachment {a} of {folder_path}[{msg_index}]: {e}")

            return buf.getvalue() if written > 0 else None

    def _extract_appointment_info(self, msg, record_props: Dict[int, Any]) -> Optional[Dict[str, Any]]:
        """Extract appointment/meeting fields from calendar messages."""
        msg_class = record_props.get(0x001a, "")
        if "IPM.Appointment" not in str(msg_class) and "IPM.Schedule" not in str(msg_class):
            return None

        location = record_props.get(PR_LOCATION) or record_props.get(PR_ONLINE_MEETING_LOCATION) or ""
        recurrence = record_props.get(PR_RECURRENCE_PATTERN) or ""
        tz = record_props.get(PR_TIMEZONE_STRING) or ""

        dt_start = None
        dt_end = None
        try:
            dt_start = msg.get_client_submit_time() or msg.get_delivery_time() or msg.get_creation_time()
        except Exception:
            pass

        return {
            "location": str(location),
            "recurrence": str(recurrence),
            "timezone": str(tz),
            "start_time": dt_start.isoformat() if isinstance(dt_start, datetime.datetime) else "",
            "end_time": dt_end.isoformat() if isinstance(dt_end, datetime.datetime) else ""
        }

    def _extract_contact_info(self, msg, record_props: Dict[int, Any]) -> Optional[Dict[str, Any]]:
        """Extract contact card fields."""
        msg_class = record_props.get(0x001a, "")
        if "IPM.Contact" not in str(msg_class):
            return None

        return {
            "display_name": str(record_props.get(PR_DISPLAY_NAME) or record_props.get(0x3a06) or ""),
            "company": str(record_props.get(PR_CONTACT_COMPANY_NAME) or ""),
            "job_title": str(record_props.get(PR_CONTACT_JOB_TITLE) or ""),
            "department": str(record_props.get(PR_CONTACT_DEPARTMENT_NAME) or ""),
            "business_phone": str(record_props.get(PR_CONTACT_BUSINESS_TELEPHONE_NUMBER) or ""),
            "home_phone": str(record_props.get(PR_CONTACT_HOME_TELEPHONE_NUMBER) or ""),
            "mobile_phone": str(record_props.get(PR_CONTACT_MOBILE_TELEPHONE_NUMBER) or record_props.get(0x3a1c) or record_props.get(0x3a09) or ""),
            "email": str(record_props.get(0x5d0a) or record_props.get(0x5d0b) or record_props.get(0x3ffa) or "")
        }

    def _get_record_properties(self, msg) -> Dict[int, Any]:
        """Extract all string/integer properties from message record sets."""
        props = {}
        try:
            for r in range(msg.get_number_of_record_sets()):
                rs = msg.get_record_set(r)
                for e in range(rs.get_number_of_entries()):
                    entry = rs.get_entry(e)
                    etype = entry.get_entry_type()
                    try:
                        val = entry.get_data_as_string()
                        if val:
                            props[etype] = val.strip()
                    except Exception:
                        try:
                            val_int = entry.get_data_as_integer()
                            if val_int is not None:
                                props[etype] = val_int
                        except Exception:
                            pass
        except Exception:
            pass
        return props

    @staticmethod
    def _decode_bytes(b: bytes) -> str:
        if not b:
            return ""
        for enc in ("utf-8", "cp1252", "iso-8859-1", "latin1", "utf-16"):
            try:
                return b.decode(enc)
            except Exception:
                pass
        return b.decode("utf-8", errors="replace")

    @staticmethod
    def _format_size(size_bytes: int) -> str:
        if size_bytes < 1024:
            return f"{size_bytes} B"
        elif size_bytes < 1024 * 1024:
            return f"{size_bytes / 1024:.1f} KB"
        elif size_bytes < 1024 * 1024 * 1024:
            return f"{size_bytes / (1024 * 1024):.1f} MB"
        else:
            return f"{size_bytes / (1024 * 1024 * 1024):.2f} GB"
