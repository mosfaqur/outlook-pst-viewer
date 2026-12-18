# Outlook PST Viewer & Multi-Archive Search Engine

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Release v2.0.0](https://img.shields.io/badge/Release-v2.0.0%20Windows%20.exe-0078D4.svg)](https://github.com/mosfaqur/outlook-pst-viewer/releases/tag/v2.0.0)
[![Rust](https://img.shields.io/badge/Rust-Pure%20Rust%20Windows%20GUI-orange.svg)](rust-viewer/README.md)
[![Python 3.9+](https://img.shields.io/badge/Python-3.9%2B-blue.svg)](https://www.python.org/downloads/)
[![SQLite FTS5](https://img.shields.io/badge/SQLite-FTS5%20Instant%20Search-003B57.svg)](https://www.sqlite.org/fts5.html)

A high-performance Outlook `.pst` / `.ost` mailbox viewer, full-text search engine, and multi-archive manager available both as a **single portable Windows desktop GUI `.exe` (~4.2 MB, pure Rust)** and as a **Linux/Docker FastAPI web server**.

Built to open and query massive archives (15 GB – 100 GB+ / 100,000+ emails) with instant FTS5 search, multi-PST selection with persistent Enable/Disable toggles, and built-in Office document previews.

---

## User Interface Screenshots

### 1. Main Mailbox & Multi-PST Tree (Fluent Light Theme)
Microsoft Fluent UI with multi-mailbox folder hierarchy, Favorites quick links, message list, recipient chips, attachment tray, and HTML body rendering.

![Main Mailbox Interface](assets/screenshots/main-ui.jpg)

---

### 2. Multi-PST Selection & Enable / Disable Manager
Select one or multiple `.pst` / `.ost` archives (via native file dialog, drag-and-drop, or upload) and toggle each mailbox **Enabled** or **Disabled** independently. Selection states and indexed data persist across restarts in `pst_index.db`.

![Multi-PST Selection Manager](assets/screenshots/pst-manager.jpg)

---

### 3. Multi-Word Global Search (Dark Theme)
Stemmed SQLite FTS5 search across all enabled PSTs with highlighted query matches, source PST tags, folder badges, and reading-pane inspection.

![Multi-Word Search Interface](assets/screenshots/search-ui.jpg)

---

### 4. In-Browser Document & Spreadsheet Viewer
Built-in pure-Rust HTML previews for `.xlsx`/`.xls`/`.ods`/`.csv`, `.docx`/`.odt`/`.rtf`, and `.pptx` slide cards (on Windows `.exe`) or headless LibreOffice PDF rendering (on Linux server), alongside native `.pdf`, image, audio, video, and code previews.

![In-Browser Document Viewer](assets/screenshots/doc-viewer.jpg)

---

## Key Capabilities

- **Portable Single-File Windows Desktop App (`rust-viewer/`)**:
  - **Zero External Non-OS DLLs**: `outlook-pst-viewer.exe` (~4.2 MB) embeds the Microsoft Fluent SPA (`rust-embed`), SQLite + FTS5 (`rusqlite` bundled), a multi-resolution `.ico` icon (`build.rs`), and Microsoft's `WebView2Loader.dll` loader shim using Windows 10/11 Edge WebView2 (`tao` + `wry`) with native file pickers (`rfd`) and `.pst`/`.ost` drag-and-drop.
  - **Pure-Rust PST/OST Parser**: Powered by `outlook-pst-ost` supporting ANSI (32-bit), Unicode (64-bit), and Outlook 2013+ 4 KiB OST (`Unicode4k`) formats, `NONE`/`PERMUTE`/`CYCLIC` decoding, Windows codepages (`PR_INTERNET_CPID` / `PR_MESSAGE_CODEPAGE`), `LZFu`/`MELA` compressed RTF, nested `.msg` attachments, and RFC-2047 headers.
  - **Pure-Rust Office Previews (No LibreOffice Needed)**: Renders `.xlsx`/`.xls`/`.ods`/`.csv` workbooks with multi-sheet tabs (`calamine`), `.docx`/`.odt`/`.rtf` formatted documents (`quick-xml` + `zip`), and `.pptx` slide cards directly to self-contained HTML.
- **Multi-PST Management & Persistence**:
  - Enable or disable multiple PST/OST archives independently, or use **Enable All**, **Disable All**, **Only**, and **Remove**.
  - Queued background indexer indexes newly enabled archives sequentially into `pst_index.db`.
  - Saved `pst_profiles` table restores your PST list and Enabled/Disabled toggle states across restarts.
- **High-Performance Full-Text Search (FTS5)**:
  - Three-tier fallback engine: Stemmed FTS5 `AND` -> Ranked FTS5 `OR` -> Substring SQL `LIKE`.
  - Searches across all currently enabled PSTs or scoped to a selected mailbox/folder.
- **Complete Mail & PIM Tooling**:
  - Mail, Calendar, Contacts, and global **Files Explorer** views.
  - Single attachment download, **Download All (`.ZIP`)**, and standard RFC-822 **Export `.EML`**.

---

## System Architecture

Server-tier overview (Linux FastAPI + LibreOffice deployment):

![3-Tier System Architecture Diagram](assets/screenshots/architecture.jpg)

Unified Rust Desktop / Python Server data flow:

```mermaid
flowchart LR
    subgraph Desktop ["Windows GUI (.exe) or Browser"]
        UI["<b>Fluent UI SPA</b><br/>(WebView2 / HTML5 / JS)"]
    end

    subgraph Engine ["Rust Axum / Python FastAPI Backend"]
        direction TB
        API["<b>REST Endpoints</b><br/>(/api/psts/*, /api/messages, /api/search)"]
        Parser["<b>PST Actor Pool</b><br/>Pure-Rust outlook-pst-ost / pypff"]
        Preview["<b>Office Preview Engine</b><br/>calamine + quick-xml / LibreOffice"]
        API -->|"Live Body / Attachments"| Parser
        API -->|"Render Office Docs"| Preview
    end

    subgraph Storage ["Disk Storage"]
        PST1["<b>Mailbox_2025.pst</b>"]
        PST2["<b>Archive_2024.pst / .ost</b>"]
        DB["<b>pst_index.db (SQLite + FTS5)</b><br/>• Messages, Folders, Attachments<br/>• FTS5 Search Index<br/>• pst_profiles (Enabled/Disabled)"]
    end

    UI <-->|"HTTP / JSON / HTML"| API
    API -->|"FTS5 Query (&lt;25ms)"| DB
    Parser -->|"Binary Read"| PST1
    Parser -->|"Binary Read"| PST2
```

---

## Installation & Usage

### Option 1: Windows Portable Desktop App (Recommended — Single `.exe`)

Download **`outlook-pst-viewer.exe`** (~4.2 MB) from [GitHub Releases](https://github.com/mosfaqur/outlook-pst-viewer/releases/tag/v2.0.0) and double-click it — no installation, Python, or LibreOffice required (requires Windows 10/11 with the standard Microsoft Edge WebView2 Runtime).

- `pst_index.db` is created right next to `outlook-pst-viewer.exe` so your search index and Enabled/Disabled PST list persist across restarts.
- Drag & drop `.pst` / `.ost` files directly onto the window, or click **+ Browse & Add .PST / .OST Files...**.
- On launch (or `--server` headless mode), the viewer serves locally over `http://127.0.0.1:<port>/` inside the native desktop window.

```powershell
# Launch native Windows desktop window (default)
.\outlook-pst-viewer.exe

# Open a specific PST directly (or pass --pst / --db / --port)
.\outlook-pst-viewer.exe D:\Mail\archive.pst
.\outlook-pst-viewer.exe --pst D:\Mail\archive.pst --db D:\Mail\pst_index.db --port 8080

# Run headless local web server mode instead of desktop window
.\outlook-pst-viewer.exe --server --host 127.0.0.1 --port 8080 --browser

# Merge and deduplicate multiple PST archives into pst_index.db
.\outlook-pst-viewer.exe merge D:\Mail\base.pst D:\Mail\historical.pst
```

#### Cross-Compiling from Linux
Requires Rust (`rustup target add x86_64-pc-windows-gnu`) and MinGW-w64 (`x86_64-w64-mingw32-gcc` and `x86_64-w64-mingw32-windres`, e.g. `apt install gcc-mingw-w64-x86-64`):
```bash
cd rust-viewer
# Windows GUI single .exe (~4.2 MB, static MinGW + embedded icon + WebView2 loader)
cargo build --release --target x86_64-pc-windows-gnu

# Native Linux headless server binary (~4.0 MB)
cargo build --release
```
See [rust-viewer/README.md](rust-viewer/README.md) for full crate structure, vendored patches, and build details.

---

### Option 2: Automated Linux Server Installer (Ubuntu / Debian / RHEL)

```bash
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer
sudo ./setup.sh
```

Installs prerequisite packages (`libpff`, `libreoffice-core-nogui`, `python3-pip`), configures the Python virtual environment, installs the `systemd` service, and starts the web viewer on port `80`.

---

### Option 3: Manual Python Server Setup

```bash
# Ubuntu / Debian prerequisites
sudo apt-get update -y
sudo apt-get install -y --no-install-recommends \
    python3 python3-pip python3-venv \
    libpff-dev pypff-tools python3-pypff \
    libreoffice-core-nogui libreoffice-writer libreoffice-calc libreoffice-impress \
    poppler-utils curl

git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer
python3 -m pip install -r requirements.txt
python3 -m uvicorn app:app --host 0.0.0.0 --port 80
```

---

### Option 4: Docker & Docker Compose

```bash
git clone https://github.com/mosfaqur/outlook-pst-viewer.git
cd outlook-pst-viewer
mkdir -p data && cp /path/to/your/mailbox.pst data/
docker-compose up -d --build
```
Access the web interface at `http://localhost:8080/`.

---

## Configuration

| Environment Variable | Default (Windows `.exe`) | Default (Linux) | Description |
| :--- | :--- | :--- | :--- |
| `PST_DIR` | `<exe_dir>` | `/root` | Primary storage directory for uploaded `.pst` / `.ost` files |
| `PST_SEARCH_PATHS` | `""` | `""` | Comma/semicolon-separated list of extra folders scanned for `.pst` / `.ost` files |
| `PST_DB_PATH` | `<exe_dir>\pst_index.db` | `<PST_DIR>/pst_index.db` | Path to the SQLite index, FTS5 search DB, and saved `pst_profiles` |

---

## REST API Reference

| Endpoint | Method | Backend | Description |
| :--- | :---: | :---: | :--- |
| `/api/status` | `GET` | Both | Active PST summary, `enabled_psts`, `enabled_count`, stats, and indexing progress |
| `/api/psts` | `GET` | Both | List discovered and saved PST/OST archives with Enabled/Disabled status & counts |
| `/api/psts/select` | `POST` | Both | Switch exclusively to one PST (`{"pst_path": "..."}`) |
| `/api/psts/toggle` | `POST` | Rust | Enable or disable an individual PST (`{"pst_path": "...", "enabled": true}`) |
| `/api/psts/selection` | `POST` | Rust | Replace full enabled PST selection (`{"pst_paths": [...]}`) |
| `/api/psts/remove` | `POST` | Rust | Remove/disable a PST from the list without deleting the file on disk |
| `/api/psts/browse` | `POST` | Rust (Win) | Open native Windows multi-file picker (`desktop mode`) |
| `/api/psts/upload` | `POST` | Both | Upload `.pst`/`.ost` archive(s) to `PST_DIR` |
| `/api/index/start` | `POST` | Both | Trigger or force background indexing (`?force=true`) across enabled PSTs |
| `/api/folders` | `GET` | Both | Retrieve folder tree (grouped by mailbox when multiple PSTs are enabled) |
| `/api/messages` | `GET` | Both | Paginated folder messages with optional `pst_path`, sorting, and filters |
| `/api/messages/detail` | `GET` | Both | Full email detail, recipient headers, inline images, and HTML/text body |
| `/api/messages/eml` | `GET` | Both | Export message as standard RFC-822 `.eml` file |
| `/api/messages/flag` | `POST` | Both | Toggle message flagged state |
| `/api/messages/read` | `POST` | Both | Toggle message read/unread state |
| `/api/search` | `GET` | Both | Multi-word FTS5 global search across enabled PSTs |
| `/api/calendar` | `GET` | Both | Paginated calendar events across enabled PSTs |
| `/api/contacts` | `GET` | Both | Paginated contacts across enabled PSTs |
| `/api/attachment` | `GET` | Both | Download or stream attachment (`?folder_path=...&msg_index=...&att_index=...&pst_path=...`) |
| `/api/attachment/preview-html` | `GET` | Rust | Pure-Rust Office document HTML preview (`.xlsx`, `.docx`, `.pptx`, `.rtf`, etc.) |
| `/api/attachment/render-pdf` | `GET` | Both | Stream PDF (or Office HTML fallback in Rust) for in-browser viewing |
| `/api/attachments/all` | `GET` | Both | Global attachment search and filter across enabled PSTs |
| `/api/attachments/zip` | `GET` | Both | Download all message attachments packaged in a `.zip` archive |

---

## License

This project is licensed under the [MIT License](LICENSE).
