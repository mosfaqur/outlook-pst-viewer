# Outlook PST Web Viewer & Deduplication Engine 📬

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Python 3.9+](https://img.shields.io/badge/Python-3.9%2B-blue.svg)](https://www.python.org/downloads/)
[![FastAPI](https://img.shields.io/badge/FastAPI-0.110%2B-009688.svg)](https://fastapi.tiangolo.com/)
[![SQLite FTS5](https://img.shields.io/badge/SQLite-FTS5%20Instant%20Search-003B57.svg)](https://www.sqlite.org/fts5.html)

A high-performance, web-based Outlook PST viewer, search engine, and multi-archive deduplication system. Built with **FastAPI**, **SQLite FTS5**, **pypff**, **LibreOffice headless rendering**, and a **Microsoft Fluent Design SPA interface**.

Designed to handle **massive PST archives (50GB - 100GB+ / 100,000+ emails)** with sub-millisecond retrieval, instant multi-word full-text search, and seamless in-browser previewing for all attachment formats (Word, PowerPoint, Excel, PDF, Images, Code, Audio, Video).

---

## 📸 UI Screenshots & Mockups

### 1. Main Mailbox & Reading Pane
*Clean Microsoft Fluent UI with folder tree, email list, unread indicators, recipient chips, attachments tray, and rich HTML body rendering.*

![Main Mailbox Interface](assets/screenshots/main-ui.jpg)

---

### 2. Smart Multi-Word Global Search (<25ms)
*Instant multi-word stemmed search with highlighted query matches, folder chips (`[Archive]`, `[Sent Items]`), and snippet extraction across 100k+ emails.*

![Multi-Word Search Interface](assets/screenshots/search-ui.jpg)

---

### 3. In-Browser Document & Presentation Viewer
*Embedded high-fidelity viewer for Word documents (`.docx`), PowerPoint slide decks (`.pptx`), Excel sheets (`.xlsx`), and PDFs with zoom, rotation, and slide navigation.*

![In-Browser Document & Presentation Viewer](assets/screenshots/doc-viewer.jpg)

---

## ✨ Key Features

- **⚡ Blazing Fast Full-Text Search (FTS5)**:
  - Sub-25ms response time across 100,000+ emails.
  - Multi-word smart stemming (e.g. searching `"Services Security Baseline"` expands plurals and verb inflections).
  - 3-tier fallback engine: Exact Stemmed FTS5 `AND` $\rightarrow$ Ranked `OR` $\rightarrow$ Substring SQL `LIKE`.
  - Global cross-folder search with real-time keyword `<mark>` highlighting.

- **📄 Universal In-Browser Document Viewer**:
  - **Word Documents (`.docx`, `.doc`, `.rtf`, `.odt`)**: Rendered directly in-browser.
  - **PowerPoint Presentations (`.pptx`, `.ppt`, `.odp`)**: Interactive slide deck viewer with page navigation.
  - **Excel Spreadsheets (`.xlsx`, `.xls`, `.ods`, `.csv`)**: Formatted table view.
  - **PDF & Images (`.pdf`, `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.bmp`, `.svg`)**: Interactive lightbox with mouse wheel zoom, 90° rotation, and full-screen mode.
  - **Audio & Video (`.mp3`, `.wav`, `.m4a`, `.mp4`, `.webm`, `.mov`)**: Built-in media player.
  - **Code & Text (`.txt`, `.log`, `.json`, `.xml`, `.sql`, `.py`, `.sh`, `.yaml`)**: Monospace code viewer.
  - **SHA-256 Preview Caching**: Converted document PDFs are cached on disk for <10ms instant subsequent loads.

- **🗃️ Multi-PST Archive Merger & Deduplication**:
  - Automatically merges disparate backup snapshots (e.g. historical 51 GB archive + latest 15 GB snapshot).
  - SHA-256 signature deduplication across subjects, senders, timestamps, attachments, and snippet hashes.
  - Generates a unified `★ Combined Master Archive` while keeping raw physical binary data safely untouched.
  - Switch between individual PST snapshots and the combined master mailbox with 1 click.

- **🎨 Modern Microsoft Fluent Design Interface**:
  - Dark Mode and Light Mode with instant theme toggle.
  - Left navigation bar: Mail, Calendar, Contacts, Files Explorer.
  - Dedicated **Files & Attachments Explorer** to filter, search, preview, and download attachments across all folders.
  - Download single attachments or 1-click **Download All Attachments (.ZIP)**.
  - Export email as standard RFC-822 **`.eml`**.

---

## 🏗️ Architecture

```mermaid
flowchart TD
    subgraph Client["Web Browser (SPA)"]
        UI["Fluent UI Interface\n(HTML5 / CSS3 / Vanilla JS)"]
    end

    subgraph Backend["FastAPI Server (:80 / :8080)"]
        API["FastAPI REST Endpoints\n(/api/messages, /api/search, /api/attachment)"]
        Parser["PSTParser (pypff)\nThread-Safe Raw Extraction"]
        LibO["Headless LibreOffice Engine\nDOCX/PPTX/XLSX -> PDF"]
        Cache["SHA-256 Preview Cache\n(/tmp/pst_preview_cache)"]
    end

    subgraph Storage["Disk Storage"]
        PST1["Nokia_Backup_25-06-2025.pst\n(Base Snapshot - 15 GB)"]
        PST2["Nokia_Backup_2025-a.pst\n(Historical Archive - 51 GB)"]
        DB["SQLite Master Database (pst_index.db)\n• Metadata & Folder Tree\n• FTS5 Full-Text Search Index\n• Deduplication Signatures"]
    end

    UI <-->|"JSON API / PDF Stream"| API
    API -->|"FTS5 Query (<25ms)"| DB
    API -->|"Read Email / Attachments"| Parser
    Parser -->|"Binary Block Read"| PST1
    Parser -->|"Binary Block Read"| PST2
    API -->|"Convert Office Docs"| LibO
    LibO <-->|"Cache PDF Previews"| Cache
```

---

## 🚀 Quick Start & Installation

### Option 1: 1-Click Automated Linux Installer (Ubuntu / Debian / RHEL)

```bash
# Clone repository
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer

# Run automated installer as root
sudo ./setup.sh
```

The script automatically installs system packages (`libpff`, `libreoffice-core-nogui`, `python3-pip`), builds the Python environment, installs the systemd service, and starts the server on port `80`.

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

#### 3. Place Your `.pst` Files
Copy your `.pst` files to `/root` or `/opt/outlook-pst` (or set `PST_SEARCH_PATHS=/path/to/psts`).

#### 4. Run the Web Server
```bash
python3 -m uvicorn app:app --host 0.0.0.0 --port 80
```
Open your browser at `http://localhost/` or `http://<server-ip>/`.

---

### Option 3: Docker & Docker Compose

```bash
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer

# Place your .pst files into ./data directory
mkdir -p data
cp /path/to/your/mailbox.pst data/

# Build and start container
docker-compose up -d --build
```
Access the application at `http://localhost:8080/`.

---

## ⚙️ Merging & Deduplicating Multiple PSTs

If you have multiple PST backups taken from the same account over time:

```bash
# Edit merge_psts.py if custom paths are needed, then run:
python3 merge_psts.py
```

This scans all messages, identifies unique historical messages, skips identical duplicates, and compiles the master database in `/root/pst_index.db`.

---

## 📡 REST API Reference

| Endpoint | Method | Description |
| :--- | :---: | :--- |
| `/api/status` | `GET` | Get current active PST archive status, total message counts, and indexing progress |
| `/api/psts` | `GET` | List all discovered PST archives and switch active mailbox |
| `/api/psts/switch` | `POST` | Switch active PST file (`{"pst_path": "..."}`) |
| `/api/folders` | `GET` | Get recursive folder hierarchy tree with message counts |
| `/api/messages` | `GET` | List messages in a folder with pagination, sorting (`timestamp`, `subject`, `size`), and filters (`unread`, `flagged`, `has_attachments`) |
| `/api/messages/detail` | `GET` | Retrieve full message details, sender/recipients, and HTML/plain text body |
| `/api/messages/export-eml` | `GET` | Export message as RFC-822 `.eml` file |
| `/api/search` | `GET` | Multi-word FTS5 search query (`?q=...&folder_path=...&page=1`) |
| `/api/attachment` | `GET` | Download or stream attachment (`?folder_path=...&msg_index=...&att_index=...`) |
| `/api/attachment/render-pdf` | `GET` | Convert Word, PowerPoint, Excel, or Visio document to PDF stream for in-browser preview |
| `/api/attachments/all` | `GET` | Global attachment search & filter for Files Explorer view |
| `/api/attachments/zip` | `GET` | Download all email attachments packaged in a `.zip` archive |

---

## 🛡️ License

This project is licensed under the [MIT License](LICENSE).
