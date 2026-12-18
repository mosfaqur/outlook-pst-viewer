# Outlook PST Web Viewer and Deduplication Engine

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Python 3.9+](https://img.shields.io/badge/Python-3.9%2B-blue.svg)](https://www.python.org/downloads/)
[![FastAPI](https://img.shields.io/badge/FastAPI-0.110%2B-009688.svg)](https://fastapi.tiangolo.com/)
[![SQLite FTS5](https://img.shields.io/badge/SQLite-FTS5%20Instant%20Search-003B57.svg)](https://www.sqlite.org/fts5.html)

A high-performance, web-based Outlook PST viewer, search engine, and multi-archive deduplication system. Built with FastAPI, SQLite FTS5, pypff, LibreOffice headless rendering, and a Microsoft Fluent Design single-page interface.

Designed to process and query massive PST archives (50 GB - 100 GB+ / 100,000+ emails) with sub-millisecond retrieval, instant multi-word full-text search, and seamless in-browser previewing for all standard attachment formats (Word, PowerPoint, Excel, PDF, Images, Code, Audio, Video).

---

## User Interface Screenshots

### 1. Main Mailbox and Reading Pane
Microsoft Fluent UI with folder hierarchy, message list, status indicators, recipient tags, attachments tray, and rich HTML body rendering.

![Main Mailbox Interface](assets/screenshots/main-ui.jpg)

---

### 2. Multi-Word Global Search
Multi-word stemmed search with highlighted query matches, folder tags (`[Archive]`, `[Sent Items]`), and contextual snippet extraction across extensive mailboxes.

![Multi-Word Search Interface](assets/screenshots/search-ui.jpg)

---

### 3. In-Browser Document and Presentation Viewer
Integrated viewer for Word documents (`.docx`), PowerPoint slide decks (`.pptx`), Excel spreadsheets (`.xlsx`), and PDFs with zoom, rotation, and slide navigation controls.

![In-Browser Document and Presentation Viewer](assets/screenshots/doc-viewer.jpg)

---

## System Capabilities

- **High-Performance Full-Text Search (FTS5)**:
  - Sub-25ms execution time across 100,000+ indexed messages.
  - Multi-word linguistic stemming and inflection matching (e.g. searching "Services Security Baseline" matches plural, singular, and related forms).
  - Three-tier fallback engine: Exact Stemmed FTS5 `AND` -> Ranked `OR` -> Substring SQL `LIKE`.
  - Global cross-folder search with real-time keyword highlighting.

- **Universal In-Browser Document Rendering**:
  - **Word Documents (`.docx`, `.doc`, `.rtf`, `.odt`)**: Rendered directly in-browser via headless conversion.
  - **PowerPoint Presentations (`.pptx`, `.ppt`, `.odp`)**: Slide deck viewer with page navigation.
  - **Excel Spreadsheets (`.xlsx`, `.xls`, `.ods`, `.csv`)**: Formatted data table rendering.
  - **PDF and Images (`.pdf`, `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.bmp`, `.svg`)**: Interactive lightbox with zoom, rotation, and full-screen support.
  - **Audio and Video (`.mp3`, `.wav`, `.m4a`, `.mp4`, `.webm`, `.mov`)**: Native in-browser media player.
  - **Source Code and Text (`.txt`, `.log`, `.json`, `.xml`, `.sql`, `.py`, `.sh`, `.yaml`)**: Monospace viewer.
  - **SHA-256 Preview Caching**: Rendered document artifacts are cached on disk for sub-10ms subsequent access.

- **Multi-PST Archive Merger and Deduplication**:
  - Automatically merges disparate backup snapshots (e.g. historical 51 GB archive and incremental 15 GB snapshot).
  - SHA-256 signature deduplication across message subjects, senders, timestamps, attachments, and body hashes.
  - Generates a unified Combined Master Archive while preserving original physical binary data integrity.
  - Seamless switching between individual PST snapshots and the combined master mailbox.

- **Enterprise Web Interface**:
  - Dark Mode and Light Mode with instant theme toggle.
  - Primary navigation: Mail, Calendar, Contacts, Files Explorer.
  - Dedicated **Files and Attachments Explorer** to filter, search, preview, and download attachments across all folders.
  - Download individual attachments or package all message attachments into a single `.zip` archive.
  - Export messages as standard RFC-822 `.eml` files.

---

## System Architecture

![3-Tier System Architecture Diagram](assets/screenshots/architecture.jpg)

```mermaid
flowchart LR
    subgraph Client ["Web Browser (SPA)"]
        UI["<b>Fluent UI Interface</b><br/>(HTML5 / CSS3 / Vanilla JS)"]
    end

    subgraph Backend ["FastAPI Server (:80 / :8080)"]
        direction TB
        API["<b>FastAPI REST Endpoints</b><br/>(/api/messages, /api/search, /api/attachment)"]
        Parser["<b>PSTParser (pypff)</b><br/>Thread-Safe Raw Extraction"]
        LibO["<b>Headless LibreOffice Engine</b><br/>DOCX/PPTX/XLSX to PDF"]
        Cache["<b>SHA-256 Preview Cache</b><br/>(/tmp/pst_preview_cache)"]

        API -->|"Read Email / Attachments"| Parser
        API -->|"Convert Office Docs"| LibO
        LibO <-->|"Cache PDF Previews"| Cache
    end

    subgraph Storage ["Disk Storage"]
        direction TB
        PST1["<b>Backup_25-06-2025.pst</b><br/>(Base Snapshot - 15 GB)"]
        PST2["<b>Backup_2025-a.pst</b><br/>(Historical Archive - 51 GB)"]
        DB["<b>SQLite Master Database (pst_index.db)</b><br/>• Metadata and Folder Tree<br/>• FTS5 Full-Text Search Index<br/>• Deduplication Signatures"]
    end

    UI <-->|"JSON API / PDF Stream"| API
    API -->|"FTS5 Query (&lt;25ms)"| DB
    Parser -->|"Binary Block Read"| PST1
    Parser -->|"Binary Block Read"| PST2

    classDef standard fill:#FFFFFF,stroke:#0F172A,stroke-width:1.5px;
    class UI,API,Parser,LibO,Cache,PST1,PST2,DB standard;
```

---

## Installation and Deployment

### Option 1: Automated Linux Installer (Ubuntu / Debian / RHEL)

```bash
# Clone repository
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer

# Run automated installer as root
sudo ./setup.sh
```

The script installs prerequisite packages (`libpff`, `libreoffice-core-nogui`, `python3-pip`), builds the Python environment, installs the systemd service, and starts the server on port `80`.

---

### Option 2: Manual Installation (Bare Metal)

#### 1. Install System Prerequisites
```bash
# Ubuntu / Debian
sudo apt-get update -y
sudo apt-get install -y --no-install-recommends \
    python3 python3-pip python3-venv \
    libpff-dev pypff-tools python3-pypff \
    libreoffice-core-nogui libreoffice-writer libreoffice-calc libreoffice-impress \
    poppler-utils curl
```

#### 2. Install Python Dependencies
```bash
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer

python3 -m pip install -r requirements.txt
```

#### 3. Place PST Files
Copy your `.pst` files to `/root` or `/opt/outlook-pst` (or configure `PST_SEARCH_PATHS=/path/to/psts`).

#### 4. Run the Web Server
```bash
python3 -m uvicorn app:app --host 0.0.0.0 --port 80
```
Access the application at `http://localhost/` or `http://<server-ip>/`.

---

### Option 3: Docker and Docker Compose

```bash
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer

# Place .pst files into ./data directory
mkdir -p data
cp /path/to/your/mailbox.pst data/

# Build and start container
docker-compose up -d --build
```
Access the application at `http://localhost:8080/`.

---

## Merging and Deduplicating Multiple PST Archives

To merge and deduplicate multiple archives from the same mailbox:

```bash
python3 merge_psts.py
```

The script indexes all messages, identifies unique historical messages, skips identical duplicates, and compiles the master database in `/root/pst_index.db`.

---

## Configuration

| Environment Variable | Default | Description |
| :--- | :--- | :--- |
| `PST_DIR` | `/root` | Primary storage directory for uploaded `.pst` / `.ost` files |
| `PST_SEARCH_PATHS` | `""` | Comma-separated list of directories scanned for `.pst` / `.ost` archives (also searched alongside `PST_DIR` and the app directory) |
| `PST_DB_PATH` | `<PST_DIR>/pst_index.db` | Path to the SQLite metadata and FTS5 index database |

---

## REST API Reference

| Endpoint | Method | Description |
| :--- | :---: | :--- |
| `/api/status` | `GET` | Retrieve active PST archive status, message counts, and indexing state |
| `/api/psts` | `GET` | List discovered PST archives |
| `/api/psts/select` | `POST` | Switch active PST file (`{"pst_path": "..."}`) within allowed search paths |
| `/api/psts/upload` | `POST` | Upload a `.pst` or `.ost` archive to `PST_DIR` |
| `/api/index/start` | `POST` | Trigger background indexing (`?force=true` to re-index) |
| `/api/folders` | `GET` | Retrieve folder hierarchy tree with live message counts |
| `/api/messages` | `GET` | Query folder messages with pagination, sorting (`timestamp`, `subject`, `size`), and filters (`unread`, `flagged`, `has_attachments`) |
| `/api/messages/detail` | `GET` | Retrieve message details, recipient headers, and body content |
| `/api/messages/eml` | `GET` | Export message as standard RFC-822 `.eml` file |
| `/api/messages/flag` | `POST` | Toggle message flagged state |
| `/api/messages/read` | `POST` | Toggle message read/unread state |
| `/api/search` | `GET` | Multi-word FTS5 search query (`?q=...&folder_path=...&page=1`) |
| `/api/calendar` | `GET` | Query paginated calendar events and search |
| `/api/contacts` | `GET` | Query paginated contacts and search |
| `/api/attachment` | `GET` | Download or stream binary attachment (`?folder_path=...&msg_index=...&att_index=...`) |
| `/api/attachment/render-pdf` | `GET` | Convert document to PDF stream for in-browser preview |
| `/api/attachments/all` | `GET` | Global attachment search and filter for Files Explorer view |
| `/api/attachments/zip` | `GET` | Download all message attachments packaged in a `.zip` archive |

---

## License

This project is licensed under the [MIT License](LICENSE).
