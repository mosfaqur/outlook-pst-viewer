"""
app.py - Outlook Web Application (OWA) Python Backend.
FastAPI server providing PST email browsing, search, attachment handling, calendar, contacts, and Fluent UI frontend.
"""

import os
import io
import re
import glob
import zipfile
import hashlib
import sqlite3
import tempfile
import subprocess
import logging
from typing import Optional, List, Dict, Any, Tuple
from contextlib import asynccontextmanager

from fastapi import FastAPI, Query, HTTPException, UploadFile, File, BackgroundTasks
from fastapi.responses import HTMLResponse, JSONResponse, Response, StreamingResponse, FileResponse
from fastapi.staticfiles import StaticFiles
from fastapi.middleware.cors import CORSMiddleware
from pydantic import BaseModel

from pst_parser import PSTParser
from indexer import PSTIndexer

# Configure logging
logging.basicConfig(level=logging.INFO, format="%(asctime)s [%(levelname)s] %(name)s: %(message)s")
logger = logging.getLogger("outlook_app")

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
PST_STORAGE_DIR = os.environ.get("PST_DIR", "/root")
STATIC_DIR = os.path.join(BASE_DIR, "static")
DB_PATH = os.environ.get("PST_DB_PATH", os.path.join(PST_STORAGE_DIR, "pst_index.db"))
PREVIEW_CACHE_DIR = "/tmp/pst_preview_cache"
os.makedirs(PREVIEW_CACHE_DIR, exist_ok=True)

# Global State
active_pst_path: Optional[str] = None
parser: Optional[PSTParser] = None
indexer: Optional[PSTIndexer] = None


COMBINED_ALIAS = "/root/Nokia_Backup_Master_Combined.pst"
parsers_pool: Dict[str, PSTParser] = {}


def get_pst_search_dirs() -> List[str]:
    """Return deduplicated list of configured PST search directories."""
    raw_paths = os.environ.get("PST_SEARCH_PATHS", "")
    env_dirs = [p.strip() for p in raw_paths.split(",") if p.strip()]
    candidates = env_dirs + [PST_STORAGE_DIR, "/root", BASE_DIR, "/root/nokia"]
    dirs: List[str] = []
    seen = set()
    for d in candidates:
        real_d = os.path.realpath(d)
        if real_d not in seen:
            seen.add(real_d)
            dirs.append(real_d)
    return dirs


def _safe_header_filename(filename: Optional[str], fallback: str = "attachment") -> str:
    """Sanitize filename for safe use inside Content-Disposition headers."""
    clean = os.path.basename(filename or "").replace('"', "").replace("\r", "").replace("\n", "").strip()
    return clean or fallback


def _is_allowed_pst_path(pst_path: str) -> bool:
    """Validate that a PST path is the combined alias or resides inside an allowed directory."""
    if pst_path == COMBINED_ALIAS:
        return True
    real_p = os.path.realpath(pst_path)
    if not real_p.lower().endswith((".pst", ".ost")):
        return False
    for allowed_dir in get_pst_search_dirs():
        try:
            if os.path.commonpath([real_p, allowed_dir]) == allowed_dir:
                return True
        except ValueError:
            continue
    return False


def find_physical_default_pst() -> Optional[str]:
    """Find the default physical .pst file on disk."""
    found_files = []
    seen = set()

    for sdir in get_pst_search_dirs():
        if os.path.exists(sdir):
            for ext in ("*.pst", "*.PST", "*.ost", "*.OST"):
                for p in glob.glob(os.path.join(sdir, ext)):
                    real_p = os.path.realpath(p)
                    if real_p not in seen and os.path.isfile(real_p) and "Combined" not in real_p:
                        seen.add(real_p)
                        try:
                            found_files.append((real_p, os.path.getsize(real_p)))
                        except Exception:
                            pass

    if found_files:
        found_files.sort(key=lambda x: x[1], reverse=True)
        return found_files[0][0]
    return None


def find_default_pst() -> Optional[str]:
    """Find the default .pst file, prioritizing the combined master archive if generated."""
    if os.path.exists(DB_PATH):
        conn = None
        try:
            conn = sqlite3.connect(DB_PATH, timeout=2.0)
            cur = conn.cursor()
            cur.execute("SELECT COUNT(*) FROM messages WHERE pst_path = ?;", (COMBINED_ALIAS,))
            c = cur.fetchone()[0]
            if c > 0:
                return COMBINED_ALIAS
        except Exception:
            pass
        finally:
            if conn:
                conn.close()

    return find_physical_default_pst()


def get_parser_for_path(pst_path: str) -> Optional[PSTParser]:
    """Get or create cached parser instance for a given physical PST file."""
    global parsers_pool
    if not pst_path:
        return None
    real_p = os.path.realpath(pst_path)
    if real_p in parsers_pool and parsers_pool[real_p].is_open():
        return parsers_pool[real_p]

    if os.path.exists(real_p):
        try:
            p = PSTParser(real_p)
            p.open()
            parsers_pool[real_p] = p
            return p
        except Exception as e:
            logger.error(f"Error opening parser for {real_p}: {e}")
    return None


BASE_PHYSICAL_PST = "/root/Nokia_Backup_25-06-2025.pst"
HISTORICAL_PHYSICAL_PST = "/root/Nokia_Backup_2025-a.pst"


def resolve_source_target(folder_path: str, msg_index: int) -> Tuple[Optional[PSTParser], str, int]:
    """Resolve physical PST file, folder, and index for a message, supporting combined multi-PST views."""
    global active_pst_path, parser
    if folder_path:
        import urllib.parse
        try:
            folder_path = urllib.parse.unquote(folder_path)
        except Exception:
            pass

    if active_pst_path and ("Combined" in active_pst_path or not os.path.exists(active_pst_path)):
        if msg_index >= 36807:
            conn = None
            try:
                conn = sqlite3.connect(DB_PATH, timeout=5.0)
                conn.row_factory = sqlite3.Row
                cur = conn.cursor()
                cur.execute("""
                    SELECT pst_path, folder_path, msg_index
                    FROM message_signatures
                    WHERE msg_id = ? AND pst_path != ?
                    LIMIT 1;
                """, (msg_index, active_pst_path))
                row = cur.fetchone()
                if row and os.path.exists(row["pst_path"]):
                    src_parser = get_parser_for_path(row["pst_path"])
                    if src_parser:
                        return src_parser, row["folder_path"], row["msg_index"]
            except Exception as e:
                logger.debug(f"Error resolving source signature: {e}")
            finally:
                if conn:
                    conn.close()

            if os.path.exists(HISTORICAL_PHYSICAL_PST):
                src_parser = get_parser_for_path(HISTORICAL_PHYSICAL_PST)
                if src_parser:
                    return src_parser, folder_path, msg_index

        # Base snapshot message (msg_index < 36807)
        if os.path.exists(BASE_PHYSICAL_PST):
            src_parser = get_parser_for_path(BASE_PHYSICAL_PST)
            if src_parser:
                return src_parser, folder_path, msg_index

    # Fallback to current active parser
    if parser:
        return parser, folder_path, msg_index
    base_p = BASE_PHYSICAL_PST if os.path.exists(BASE_PHYSICAL_PST) else find_physical_default_pst()
    fallback_parser = get_parser_for_path(base_p)
    return fallback_parser, folder_path, msg_index


def init_pst(pst_path: str):
    """Initialize parser and indexer for a given PST file or combined archive."""
    global active_pst_path, parser, indexer

    if indexer is None:
        indexer = PSTIndexer(DB_PATH)

    if pst_path == COMBINED_ALIAS or "Combined" in pst_path:
        active_pst_path = COMBINED_ALIAS
        # Primary base physical parser
        base_p = find_physical_default_pst()
        if base_p:
            parser = get_parser_for_path(base_p)
        return

    active_pst_path = os.path.abspath(pst_path)
    parser = get_parser_for_path(active_pst_path)

    # Start background indexing
    if parser:
        indexer.start_indexing(parser)


@asynccontextmanager
async def lifespan(app: FastAPI):
    # Startup
    logger.info("Initializing Outlook Web Application...")
    default_pst = find_default_pst()
    if default_pst:
        logger.info(f"Auto-detected PST file: {default_pst}")
        try:
            init_pst(default_pst)
        except Exception as e:
            logger.error(f"Error opening default PST {default_pst}: {e}")
    else:
        logger.warning("No .pst files found in directory. Awaiting user upload/selection.")

    yield

    # Shutdown
    logger.info("Shutting down Outlook Web Application...")
    if parser:
        parser.close()


app = FastAPI(title="Outlook PST Web Viewer", lifespan=lifespan)

app.add_middleware(
    CORSMiddleware,
    allow_origins=["*"],
    allow_credentials=True,
    allow_methods=["*"],
    allow_headers=["*"],
)


# ==========================================
# Models
# ==========================================
class PSTSelectRequest(BaseModel):
    pst_path: str


class FlagToggleRequest(BaseModel):
    folder_path: str
    msg_index: int
    is_flagged: bool


class ReadToggleRequest(BaseModel):
    folder_path: str
    msg_index: int
    is_read: bool


# ==========================================
# API Routes
# ==========================================

@app.get("/api/psts")
def list_psts():
    """List available PST files in configured search directories."""
    pst_files = []
    seen = set()

    for sdir in get_pst_search_dirs():
        if os.path.exists(sdir):
            for ext in ("*.pst", "*.PST", "*.ost", "*.OST"):
                for fpath in glob.glob(os.path.join(sdir, ext)):
                    real_p = os.path.realpath(fpath)
                    if real_p not in seen and os.path.isfile(real_p):
                        seen.add(real_p)
                        try:
                            size_bytes = os.path.getsize(real_p)
                            pst_files.append({
                                "path": real_p,
                                "filename": os.path.basename(real_p),
                                "size_bytes": size_bytes,
                                "formatted_size": PSTParser._format_size(size_bytes),
                                "is_active": (active_pst_path is not None and os.path.realpath(active_pst_path) == real_p)
                            })
                        except Exception:
                            pass

    pst_files.sort(key=lambda x: x["size_bytes"], reverse=True)

    # Add combined master archive if present in database
    conn = None
    try:
        conn = sqlite3.connect(DB_PATH, timeout=2.0)
        cur = conn.cursor()
        cur.execute("SELECT COUNT(*) FROM messages WHERE pst_path = ?;", (COMBINED_ALIAS,))
        comb_count = cur.fetchone()[0]
        if comb_count > 0:
            total_src_size = sum(x["size_bytes"] for x in pst_files if "Combined" not in x["path"])
            pst_files.insert(0, {
                "path": COMBINED_ALIAS,
                "filename": f"Combined Master Archive (All Mailboxes - {comb_count:,} items)",
                "size_bytes": total_src_size,
                "formatted_size": PSTParser._format_size(total_src_size),
                "is_active": (active_pst_path == COMBINED_ALIAS),
                "is_combined": True
            })
    except Exception as e:
        logger.debug(f"Error checking combined records: {e}")
    finally:
        if conn:
            conn.close()

    return {
        "psts": pst_files,
        "active_pst": active_pst_path,
        "active_filename": os.path.basename(active_pst_path) if active_pst_path else None
    }


@app.post("/api/psts/select")
def select_pst(req: PSTSelectRequest):
    """Switch active PST file."""
    if not _is_allowed_pst_path(req.pst_path):
        raise HTTPException(status_code=403, detail="PST path is not in an allowed storage directory")
    if req.pst_path != COMBINED_ALIAS and not os.path.exists(req.pst_path):
        raise HTTPException(status_code=404, detail="PST file not found")

    try:
        init_pst(req.pst_path)
        return {
            "success": True,
            "active_pst": active_pst_path,
            "filename": os.path.basename(active_pst_path)
        }
    except Exception as e:
        logger.error(f"Failed to switch PST: {e}")
        raise HTTPException(status_code=500, detail=str(e))


@app.post("/api/psts/upload")
async def upload_pst(file: UploadFile = File(...)):
    """Upload a new .pst file directly into storage directory."""
    raw_name = file.filename or ""
    safe_name = os.path.basename(raw_name.replace("\\", "/")).strip()
    if not safe_name or safe_name.startswith(".") or not safe_name.lower().endswith((".pst", ".ost")):
        raise HTTPException(status_code=400, detail="Only valid .pst and .ost filenames are supported")

    os.makedirs(PST_STORAGE_DIR, exist_ok=True)
    dest_path = os.path.realpath(os.path.join(PST_STORAGE_DIR, safe_name))
    storage_real = os.path.realpath(PST_STORAGE_DIR)
    if os.path.commonpath([dest_path, storage_real]) != storage_real:
        raise HTTPException(status_code=400, detail="Invalid filename")

    try:
        with open(dest_path, "wb") as f:
            while chunk := await file.read(1024 * 1024 * 10):  # 10MB chunks
                f.write(chunk)

        init_pst(dest_path)
        return {
            "success": True,
            "path": dest_path,
            "filename": safe_name,
            "size_bytes": os.path.getsize(dest_path)
        }
    except Exception as e:
        logger.error(f"Error uploading PST: {e}")
        raise HTTPException(status_code=500, detail=f"Upload failed: {str(e)}")


@app.get("/api/status")
def get_status():
    """Get real-time indexing status and PST statistics."""
    if not active_pst_path or not indexer:
        return {
            "has_pst": False,
            "active_pst": None,
            "active_filename": None,
            "stats": None
        }

    stats = indexer.get_stats(active_pst_path)

    return {
        "has_pst": True,
        "active_pst": active_pst_path,
        "active_filename": os.path.basename(active_pst_path) if active_pst_path else None,
        "stats": stats
    }


@app.post("/api/index/start")
def trigger_reindex(force: bool = False):
    """Trigger re-indexing of the active PST."""
    if not parser or not indexer:
        raise HTTPException(status_code=400, detail="No active PST file")

    indexer.start_indexing(parser, force=force)
    return {"success": True, "message": "Indexing started"}


@app.get("/api/folders")
def get_folders():
    """Get hierarchical folder tree with message counts."""
    if not active_pst_path:
        raise HTTPException(status_code=400, detail="No active PST file")

    if indexer and (active_pst_path == COMBINED_ALIAS or "Combined" in active_pst_path or indexer.is_pst_indexed(active_pst_path)):
        try:
            db_tree = indexer.get_folder_tree(active_pst_path)
            if db_tree:
                return {"tree": db_tree}
        except Exception as e:
            logger.warning(f"Error getting folder tree from SQLite index: {e}")

    if parser:
        try:
            tree = parser.get_folder_tree()
            return {"tree": tree}
        except Exception as e:
            logger.error(f"Error getting folder tree from parser: {e}")

    # Fallback to default physical PST parser
    base_p = find_default_pst()
    if base_p:
        p = get_parser_for_path(base_p)
        if p:
            return {"tree": p.get_folder_tree()}

    return {"tree": []}


@app.get("/api/messages")
def get_messages(
    folder_path: str = Query(..., description="Path to folder in PST"),
    page: int = Query(1, ge=1),
    page_size: int = Query(50, ge=1, le=200),
    sort_by: str = Query("timestamp", pattern="^(timestamp|subject|sender_name|size)$"),
    sort_dir: str = Query("desc", pattern="^(asc|desc|ASC|DESC)$"),
    filter_type: str = Query("all", pattern="^(all|unread|flagged|has_attachments)$"),
    search_query: Optional[str] = Query(None)
):
    """Get paginated list of messages in a folder."""
    if not active_pst_path:
        raise HTTPException(status_code=400, detail="No active PST file")

    offset = (page - 1) * page_size

    # Check if we have indexed messages in SQLite
    if indexer:
        try:
            messages, total = indexer.query_messages(
                pst_path=active_pst_path,
                folder_path=folder_path,
                filter_type=filter_type,
                sort_by=sort_by,
                sort_dir=sort_dir,
                search_query=search_query,
                offset=offset,
                limit=page_size
            )
            if total > 0 or search_query or filter_type != "all" or indexer.is_pst_indexed(active_pst_path):
                return {
                    "messages": messages,
                    "total": total,
                    "page": page,
                    "page_size": page_size,
                    "total_pages": (total + page_size - 1) // page_size if total > 0 else 1,
                    "source": "indexed"
                }
        except Exception as e:
            logger.warning(f"SQLite query fallback to live PST reader: {e}")

    # Fallback to direct PST reading if not yet in SQLite index
    if parser:
        messages, total = parser.get_messages_summary_in_folder(
            folder_path=folder_path,
            offset=offset,
            limit=page_size
        )

        return {
            "messages": messages,
            "total": total,
            "page": page,
            "page_size": page_size,
            "total_pages": (total + page_size - 1) // page_size if total > 0 else 1,
            "source": "live"
        }

    return {
        "messages": [],
        "total": 0,
        "page": page,
        "page_size": page_size,
        "total_pages": 1,
        "source": "empty"
    }


@app.get("/api/messages/detail")
def get_message_detail(
    folder_path: str = Query(...),
    msg_index: int = Query(...)
):
    """Get full message detail including HTML/Plain body, recipients, and attachments."""
    target_parser, target_folder, target_idx = resolve_source_target(folder_path, msg_index)
    if not target_parser:
        raise HTTPException(status_code=400, detail="No active PST parser")

    detail = target_parser.get_message_detail(
        target_folder,
        target_idx,
        public_folder_path=folder_path,
        public_msg_index=msg_index,
    )
    if not detail:
        raise HTTPException(status_code=404, detail="Message not found")

    detail["folder_path"] = folder_path
    detail["msg_index"] = msg_index
    return detail


@app.get("/api/messages/eml")
def download_eml(
    folder_path: str = Query(...),
    msg_index: int = Query(...)
):
    """Download message as RFC822 .eml file."""
    target_parser, target_folder, target_idx = resolve_source_target(folder_path, msg_index)
    if not target_parser:
        raise HTTPException(status_code=400, detail="No active PST parser")

    eml_bytes = target_parser.export_eml(target_folder, target_idx)
    if not eml_bytes:
        raise HTTPException(status_code=404, detail="Failed to generate EML")

    filename = f"email_{msg_index}.eml"
    return Response(
        content=eml_bytes,
        media_type="message/rfc822",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'}
    )


@app.get("/api/attachment")
def get_attachment(
    folder_path: str = Query(...),
    msg_index: int = Query(...),
    att_index: int = Query(...),
    inline: int = Query(0)
):
    """Download or view an attachment."""
    target_parser, target_folder, target_idx = resolve_source_target(folder_path, msg_index)
    if not target_parser:
        raise HTTPException(status_code=400, detail="No active PST parser")

    data, filename, mime = target_parser.get_attachment_data(target_folder, target_idx, att_index)
    if data is None:
        raise HTTPException(status_code=404, detail="Attachment not found")

    disposition = "inline" if inline else "attachment"
    safe_filename = _safe_header_filename(filename)
    return Response(
        content=data,
        media_type=mime,
        headers={"Content-Disposition": f'{disposition}; filename="{safe_filename}"'}
    )


@app.get("/api/attachment/render-pdf")
def render_attachment_pdf(
    folder_path: str = Query(...),
    msg_index: int = Query(...),
    att_index: int = Query(...)
):
    """Convert Office documents (DOC, DOCX, PPT, PPTX, XLS, XLSX, RTF, ODT, ODP) to high-fidelity PDF for in-browser viewing."""
    target_parser, target_folder, target_idx = resolve_source_target(folder_path, msg_index)
    if not target_parser:
        raise HTTPException(status_code=400, detail="No active PST parser")

    data, filename, mime = target_parser.get_attachment_data(target_folder, target_idx, att_index)
    if data is None or not data:
        raise HTTPException(status_code=404, detail="Attachment not found")

    safe_filename = _safe_header_filename(filename, "document")
    content_hash = hashlib.sha256(data).hexdigest()[:24]
    cached_pdf = os.path.join(PREVIEW_CACHE_DIR, f"{content_hash}.pdf")

    if os.path.exists(cached_pdf) and os.path.getsize(cached_pdf) > 0:
        return FileResponse(
            cached_pdf,
            media_type="application/pdf",
            headers={"Content-Disposition": f'inline; filename="{safe_filename}.pdf"', "X-Preview-Cached": "1"}
        )

    raw_ext = os.path.splitext(safe_filename)[1].lower() if safe_filename else ".docx"
    ext = re.sub(r"[^a-z0-9.]", "", raw_ext)
    if not ext or ext == ".":
        ext = ".docx"

    if ext == ".pdf":
        return Response(
            content=data,
            media_type="application/pdf",
            headers={"Content-Disposition": f'inline; filename="{safe_filename}"'}
        )

    try:
        with tempfile.TemporaryDirectory(prefix="libo_", dir=PREVIEW_CACHE_DIR) as work_dir:
            temp_src = os.path.join(work_dir, f"src_{content_hash}{ext}")
            libo_profile = os.path.join(work_dir, "profile")
            with open(temp_src, "wb") as f:
                f.write(data)

            cmd = [
                "libreoffice",
                f"-env:UserInstallation=file://{libo_profile}",
                "--headless",
                "--invisible",
                "--nologo",
                "--nodefault",
                "--nofirststartwizard",
                "--convert-to", "pdf",
                "--outdir", work_dir,
                temp_src
            ]
            res = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30)
            generated_pdf = os.path.join(work_dir, f"src_{content_hash}.pdf")

            if os.path.exists(generated_pdf) and os.path.getsize(generated_pdf) > 0:
                tmp_target = os.path.join(PREVIEW_CACHE_DIR, f"{content_hash}.{os.getpid()}.{id(data)}.pdf.tmp")
                with open(generated_pdf, "rb") as src_f, open(tmp_target, "wb") as dst_f:
                    dst_f.write(src_f.read())
                os.replace(tmp_target, cached_pdf)
                return FileResponse(
                    cached_pdf,
                    media_type="application/pdf",
                    headers={"Content-Disposition": f'inline; filename="{safe_filename}.pdf"'}
                )
            else:
                logger.warning(f"LibreOffice conversion failed: {res.stderr.decode('utf-8', errors='ignore')}")
                raise HTTPException(status_code=500, detail="Failed to convert document to PDF")
    except subprocess.TimeoutExpired:
        raise HTTPException(status_code=504, detail="Document rendering timed out")
    except HTTPException:
        raise
    except Exception as e:
        logger.error(f"Error converting document {filename}: {e}")
        raise HTTPException(status_code=500, detail=f"Rendering error: {str(e)}")


@app.get("/api/attachments/zip")
def download_all_attachments_zip(
    folder_path: str = Query(...),
    msg_index: int = Query(...)
):
    """Download all attachments of a message bundled in a .zip archive."""
    target_parser, target_folder, target_idx = resolve_source_target(folder_path, msg_index)
    if not target_parser:
        raise HTTPException(status_code=400, detail="No active PST parser")

    zip_buffer = target_parser.get_all_attachments_zip(target_folder, target_idx)
    if not zip_buffer:
        raise HTTPException(status_code=404, detail="No attachments found for message")

    zip_name = f"attachments_msg_{msg_index}.zip"
    return Response(
        content=zip_buffer,
        media_type="application/zip",
        headers={"Content-Disposition": f'attachment; filename="{zip_name}"'}
    )


@app.get("/api/attachments/all")
def query_all_attachments(
    query: Optional[str] = Query(None),
    file_type: Optional[str] = Query(None),
    extension: Optional[str] = Query(None),
    folder_path: Optional[str] = Query(None),
    page: int = Query(1, ge=1),
    page_size: int = Query(50, ge=1, le=200)
):
    """Explore and search all attachments across the whole PST."""
    if not active_pst_path or not indexer:
        raise HTTPException(status_code=400, detail="No active PST file")

    offset = (page - 1) * page_size
    items, total = indexer.query_attachments(
        pst_path=active_pst_path,
        query=query,
        file_type=file_type,
        extension=extension,
        folder_path=folder_path,
        offset=offset,
        limit=page_size
    )

    return {
        "attachments": items,
        "total": total,
        "page": page,
        "page_size": page_size,
        "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
    }


@app.get("/api/search")
def global_search(
    q: str = Query(..., min_length=1),
    folder_path: Optional[str] = Query(None),
    has_attachment: Optional[bool] = Query(None),
    date_from: Optional[int] = Query(None),
    date_to: Optional[int] = Query(None),
    page: int = Query(1, ge=1),
    page_size: int = Query(50, ge=1, le=200)
):
    """Full-text global search across the entire PST archive."""
    if not active_pst_path or not indexer:
        raise HTTPException(status_code=400, detail="No active PST file")

    offset = (page - 1) * page_size
    results, total = indexer.global_search(
        pst_path=active_pst_path,
        query=q,
        folder_path=folder_path,
        has_attachment=has_attachment,
        date_from=date_from,
        date_to=date_to,
        offset=offset,
        limit=page_size
    )

    return {
        "results": results,
        "total": total,
        "page": page,
        "page_size": page_size,
        "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
    }


@app.post("/api/messages/flag")
def toggle_flag(req: FlagToggleRequest):
    """Toggle flag state for a message."""
    if not active_pst_path or not indexer:
        raise HTTPException(status_code=400, detail="No active PST file")

    indexer.toggle_flag(active_pst_path, req.folder_path, req.msg_index, req.is_flagged)
    return {"success": True, "is_flagged": req.is_flagged}


@app.post("/api/messages/read")
def toggle_read(req: ReadToggleRequest):
    """Toggle read state for a message."""
    if not active_pst_path or not indexer:
        raise HTTPException(status_code=400, detail="No active PST file")

    indexer.toggle_read(active_pst_path, req.folder_path, req.msg_index, req.is_read)
    return {"success": True, "is_read": req.is_read}


def _resolve_special_folder(folder_type: str, default_path: str) -> str:
    """Resolve special folder path (e.g., calendar, contacts) dynamically from index or parser tree."""
    if indexer and active_pst_path:
        try:
            found = indexer.find_folder_by_type(active_pst_path, folder_type, "")
            if found:
                return found
        except Exception:
            pass
    if parser:
        try:
            stack = list(parser.get_folder_tree())
            while stack:
                node = stack.pop(0)
                if node.get("type") == folder_type and node.get("message_count", 0) > 0:
                    return node["path"]
                stack.extend(node.get("children") or [])
        except Exception:
            pass
    return default_path


@app.get("/api/calendar")
def get_calendar_events(
    page: int = Query(1, ge=1),
    page_size: int = Query(100, ge=1, le=500),
    search: Optional[str] = Query(None)
):
    """Get calendar events from the Calendar folder."""
    if not parser or not active_pst_path:
        raise HTTPException(status_code=400, detail="No active PST file")

    cal_folder_path = _resolve_special_folder("calendar", "Top of Outlook data file/Calendar")
    events = []
    total = 0

    if indexer:
        messages, total = indexer.query_messages(
            pst_path=active_pst_path,
            folder_path=cal_folder_path,
            search_query=search,
            offset=(page - 1) * page_size,
            limit=page_size
        )
        if total > 0 or search or indexer.is_pst_indexed(active_pst_path):
            for m in messages:
                events.append({
                    "msg_index": m["msg_index"],
                    "folder_path": cal_folder_path,
                    "subject": m["subject"],
                    "organizer": m["sender_name"],
                    "date_str": m["date_str"],
                    "timestamp": m["timestamp"],
                    "snippet": m["snippet"],
                    "has_attachments": m["has_attachments"]
                })
            return {
                "events": events,
                "total": total,
                "page": page,
                "page_size": page_size,
                "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
            }

    # Fallback live read
    messages, total = parser.get_messages_summary_in_folder(
        cal_folder_path, offset=(page - 1) * page_size, limit=page_size
    )
    for m in messages:
        events.append({
            "msg_index": m["msg_index"],
            "folder_path": cal_folder_path,
            "subject": m["subject"],
            "organizer": m["sender_name"],
            "date_str": m["date_str"],
            "timestamp": m["timestamp"],
            "snippet": m["snippet"],
            "has_attachments": m["has_attachments"]
        })

    return {
        "events": events,
        "total": total,
        "page": page,
        "page_size": page_size,
        "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
    }


@app.get("/api/contacts")
def get_contacts(
    page: int = Query(1, ge=1),
    page_size: int = Query(100, ge=1, le=500),
    search: Optional[str] = Query(None)
):
    """Get contacts from Contacts folder."""
    if not parser or not active_pst_path:
        raise HTTPException(status_code=400, detail="No active PST file")

    contacts_path = _resolve_special_folder("contacts", "Top of Outlook data file/Contacts")
    contacts_list = []
    total = 0

    if indexer:
        messages, total = indexer.query_messages(
            pst_path=active_pst_path,
            folder_path=contacts_path,
            search_query=search,
            offset=(page - 1) * page_size,
            limit=page_size
        )
        if total > 0 or search or indexer.is_pst_indexed(active_pst_path):
            for m in messages:
                contacts_list.append({
                    "msg_index": m["msg_index"],
                    "folder_path": contacts_path,
                    "name": m["subject"],
                    "email": m["sender_email"],
                    "snippet": m["snippet"]
                })
            return {
                "contacts": contacts_list,
                "total": total,
                "page": page,
                "page_size": page_size,
                "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
            }

    # Fallback live read
    messages, total = parser.get_messages_summary_in_folder(
        contacts_path, offset=(page - 1) * page_size, limit=page_size
    )
    for m in messages:
        contacts_list.append({
            "msg_index": m["msg_index"],
            "folder_path": contacts_path,
            "name": m["subject"],
            "email": m["sender_email"],
            "snippet": m["snippet"]
        })

    return {
        "contacts": contacts_list,
        "total": total,
        "page": page,
        "page_size": page_size,
        "total_pages": (total + page_size - 1) // page_size if total > 0 else 1
    }


# ==========================================
# Static Files & SPA Mounting
# ==========================================
os.makedirs(STATIC_DIR, exist_ok=True)
os.makedirs(os.path.join(STATIC_DIR, "css"), exist_ok=True)
os.makedirs(os.path.join(STATIC_DIR, "js"), exist_ok=True)
os.makedirs(os.path.join(STATIC_DIR, "icons"), exist_ok=True)

app.mount("/static", StaticFiles(directory=STATIC_DIR), name="static")


@app.get("/", response_class=HTMLResponse)
def index():
    """Serve Outlook Web Application Single Page App."""
    index_file = os.path.join(STATIC_DIR, "index.html")
    if os.path.exists(index_file):
        with open(index_file, "r", encoding="utf-8") as f:
            return f.read()
    return HTMLResponse("<h1>Outlook PST Viewer: Loading UI...</h1>")


if __name__ == "__main__":
    import uvicorn
    uvicorn.run("app:app", host="0.0.0.0", port=8000, reload=False)
