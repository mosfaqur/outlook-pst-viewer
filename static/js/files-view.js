/**
 * files-view.js - Central Attachments Explorer Controller
 */

const FilesView = {
  attachments: [],
  currentPage: 1,
  pageSize: 50,
  totalPages: 1,
  searchQuery: "",
  fileTypeFilter: "",

  async init() {
    this.bindEvents();
    await this.loadFiles();
  },

  bindEvents() {
    const searchInput = document.getElementById("files-search-input");
    if (searchInput) {
      let debounceTimer = null;
      searchInput.addEventListener("input", (e) => {
        clearTimeout(debounceTimer);
        debounceTimer = setTimeout(() => {
          this.searchQuery = e.target.value;
          this.currentPage = 1;
          this.loadFiles();
        }, 300);
      });
    }

    const typeSelect = document.getElementById("files-type-filter");
    if (typeSelect) {
      typeSelect.addEventListener("change", (e) => {
        this.fileTypeFilter = e.target.value;
        this.currentPage = 1;
        this.loadFiles();
      });
    }
  },

  async loadFiles() {
    const tableBody = document.getElementById("files-table-body");
    if (!tableBody) return;

    tableBody.innerHTML = `
      <tr>
        <td colspan="5" style="text-align: center; padding: 40px;">
          <div class="spinner" style="width: 28px; height: 28px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin: 0 auto 12px auto;"></div>
          <div>Loading attachments across archive...</div>
        </td>
      </tr>
    `;

    try {
      const data = await API.getAttachments({
        query: this.searchQuery,
        fileType: this.fileTypeFilter,
        page: this.currentPage,
        pageSize: this.pageSize
      });

      this.attachments = data.attachments || [];
      this.totalPages = data.total_pages || 1;

      const titleCount = document.getElementById("files-total-count");
      if (titleCount) {
        titleCount.textContent = `${data.total.toLocaleString()} total files`;
      }

      this.renderFiles();
    } catch (err) {
      console.error("Error loading files:", err);
      tableBody.innerHTML = `
        <tr>
          <td colspan="5" style="text-align: center; color: #d13438; padding: 40px;">
            Error loading files: ${err.message}
          </td>
        </tr>
      `;
    }
  },

  renderFiles() {
    const tableBody = document.getElementById("files-table-body");
    if (!tableBody) return;

    if (!this.attachments || this.attachments.length === 0) {
      tableBody.innerHTML = `
        <tr>
          <td colspan="5" style="text-align: center; padding: 40px; color: var(--mail-snippet-text);">
            No attachments found matching your criteria.
          </td>
        </tr>
      `;
      return;
    }

    tableBody.innerHTML = "";

    this.attachments.forEach((att, idx) => {
      const tr = document.createElement("tr");
      const iconSvg = MailView.getFileIconSvg(att.extension, att.is_image, att.is_pdf);
      const dateStr = att.date_str ? new Date(att.date_str).toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' }) : "";

      tr.innerHTML = `
        <td>
          <div style="display: flex; align-items: center; gap: 8px;">
            <span style="display: flex; align-items: center;">${iconSvg}</span>
            <span style="font-weight: 600; color: var(--reading-text); word-break: break-all;">
              ${this.escapeHtml(att.filename)}
            </span>
          </div>
        </td>
        <td style="color: var(--reading-meta-label); white-space: nowrap;">${att.formatted_size}</td>
        <td style="max-width: 250px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;" title="${this.escapeHtml(att.subject || '')}">
          ${this.escapeHtml(att.subject || '(No Subject)')}
        </td>
        <td style="color: var(--reading-meta-label); white-space: nowrap;">${dateStr}</td>
        <td style="white-space: nowrap;">
          <div style="display: flex; align-items: center; gap: 6px;">
            <button class="btn-secondary" style="padding: 2px 6px; font-size: 11px;" onclick="FilesView.openPreview(${idx})">
              Preview
            </button>
            <a href="${att.download_url}" class="btn-secondary" style="padding: 2px 6px; font-size: 11px; text-decoration: none; color: inherit;" download>
              Download
            </a>
            <button class="btn-secondary" style="padding: 2px 6px; font-size: 11px;" onclick="FilesView.jumpToEmail('${encodeURIComponent(att.folder_path)}', ${att.msg_index})">
              Go to Email &rarr;
            </button>
          </div>
        </td>
      `;

      tableBody.appendChild(tr);
    });
  },

  openPreview(idx) {
    const att = this.attachments[idx];
    if (!att) return;
    MailView.previewAttachment(att.preview_url, att.filename, att.extension, att.formatted_size, att.download_url);
  },

  async jumpToEmail(encodedFolderPath, msgIndex) {
    const folderPath = decodeURIComponent(encodedFolderPath);
    App.switchView("mail");
    await MailView.selectFolder(folderPath);
    const detail = await API.getMessageDetail(folderPath, msgIndex);
    MailView.renderReadingPane(detail);
  },

  escapeHtml(str) {
    if (!str) return "";
    return str.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  }
};
