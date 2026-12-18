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
  eventsBound: false,

  async init() {
    this.bindEvents();
    await this.loadFiles();
  },

  bindEvents() {
    if (this.eventsBound) return;
    this.eventsBound = true;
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
      const scrollParent = tableBody.closest(".view-content-body");
      if (scrollParent) scrollParent.scrollTop = 0;
    } catch (err) {
      console.error("Error loading files:", err);
      tableBody.innerHTML = `
        <tr>
          <td colspan="5" style="text-align: center; color: #d13438; padding: 40px;">
            Error loading files: ${this.escapeHtml(err.message)}
          </td>
        </tr>
      `;
    }
  },

  renderFiles() {
    const tableBody = document.getElementById("files-table-body");
    if (!tableBody) return;

    const oldPag = document.getElementById("files-pagination");
    if (oldPag) oldPag.remove();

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
        <td style="color: var(--reading-meta-label); white-space: nowrap;">${this.escapeHtml(att.formatted_size)}</td>
        <td style="max-width: 250px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;" title="${this.escapeHtml(att.subject || '')}">
          ${this.escapeHtml(att.subject || '(No Subject)')}
        </td>
        <td style="color: var(--reading-meta-label); white-space: nowrap;">${this.escapeHtml(dateStr)}</td>
        <td style="white-space: nowrap;">
          <div style="display: flex; align-items: center; gap: 6px;">
            <button class="btn-secondary file-preview-btn" style="padding: 2px 6px; font-size: 11px;">
              Preview
            </button>
            <a href="${this.escapeHtml(att.download_url)}" class="btn-secondary" style="padding: 2px 6px; font-size: 11px; text-decoration: none; color: inherit;" download>
              Download
            </a>
            <button class="btn-secondary file-goto-btn" style="padding: 2px 6px; font-size: 11px;">
              Go to Email &rarr;
            </button>
          </div>
        </td>
      `;

      tr.querySelector(".file-preview-btn")?.addEventListener("click", () => this.openPreview(idx));
      tr.querySelector(".file-goto-btn")?.addEventListener("click", () => this.jumpToEmail(att.folder_path, att.msg_index, att.pst_path || null));
      tableBody.appendChild(tr);
    });

    const scrollParent = tableBody.closest(".view-content-body");
    if (this.totalPages > 1 && scrollParent) {
      const pagEl = document.createElement("div");
      pagEl.id = "files-pagination";
      pagEl.style.display = "flex";
      pagEl.style.alignItems = "center";
      pagEl.style.justifyContent = "space-between";
      pagEl.style.padding = "12px 20px";
      pagEl.style.borderTop = "1px solid var(--border-color)";
      pagEl.style.background = "var(--sidebar-bg)";

      pagEl.innerHTML = `
        <button class="btn-secondary" ${this.currentPage <= 1 ? 'disabled' : ''}>&larr; Previous</button>
        <span style="font-size: 13px;">Page ${this.currentPage} of ${this.totalPages.toLocaleString()}</span>
        <button class="btn-secondary" ${this.currentPage >= this.totalPages ? 'disabled' : ''}>Next &rarr;</button>
      `;

      const [prevBtn, , nextBtn] = pagEl.children;
      prevBtn.onclick = () => {
        if (this.currentPage > 1) {
          this.currentPage--;
          this.loadFiles();
        }
      };
      nextBtn.onclick = () => {
        if (this.currentPage < this.totalPages) {
          this.currentPage++;
          this.loadFiles();
        }
      };

      scrollParent.appendChild(pagEl);
    }
  },

  openPreview(idx) {
    const att = this.attachments[idx];
    if (!att) return;
    MailView.previewAttachment(att.preview_url, att.filename, att.extension, att.formatted_size, att.download_url);
  },

  async jumpToEmail(folderPath, msgIndex, pstPath = null) {
    await MailView.openSpecificMessage(folderPath, msgIndex, pstPath);
  },

  escapeHtml(str) {
    if (!str) return "";
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#039;");
  }
};
