/**
 * mail-view.js - Mail List and Reading Pane Controller
 */

const MailView = {
  currentFolder: null,
  currentPstPath: null,
  currentPage: 1,
  pageSize: 50,
  totalPages: 1,
  sortBy: "timestamp",
  sortDir: "desc",
  filterType: "all",
  searchQuery: "",
  messages: [],
  selectedMessage: null,
  selectedMsgIndex: null,
  selectedMsgDom: null,

  init() {
    this.bindEvents();
  },

  bindEvents() {
    // Filter tabs (All, Unread, Flagged, Has Files)
    document.querySelectorAll(".filter-tab-btn").forEach(btn => {
      btn.addEventListener("click", (e) => {
        document.querySelectorAll(".filter-tab-btn").forEach(b => b.classList.remove("active"));
        btn.classList.add("active");
        this.filterType = btn.dataset.filter || "all";
        this.currentPage = 1;
        this.loadMessages();
      });
    });

    // Sort select
    const sortSelect = document.getElementById("mail-sort-select");
    if (sortSelect) {
      sortSelect.addEventListener("change", (e) => {
        const val = e.target.value;
        if (val === "newest") {
          this.sortBy = "timestamp";
          this.sortDir = "desc";
        } else if (val === "oldest") {
          this.sortBy = "timestamp";
          this.sortDir = "asc";
        } else if (val === "from") {
          this.sortBy = "sender_name";
          this.sortDir = "asc";
        } else if (val === "subject") {
          this.sortBy = "subject";
          this.sortDir = "asc";
        } else if (val === "size") {
          this.sortBy = "size";
          this.sortDir = "desc";
        }
        this.currentPage = 1;
        this.loadMessages();
      });
    }

    // Reading pane action buttons
    document.getElementById("btn-reply")?.addEventListener("click", () => this.simulateReply("Reply"));
    document.getElementById("btn-reply-all")?.addEventListener("click", () => this.simulateReply("Reply All"));
    document.getElementById("btn-forward")?.addEventListener("click", () => this.simulateReply("Forward"));
    document.getElementById("btn-export-eml")?.addEventListener("click", () => this.downloadEML());
    document.getElementById("btn-view-headers")?.addEventListener("click", () => this.showRawHeadersModal());
    document.getElementById("btn-print")?.addEventListener("click", () => this.printMessage());
    document.getElementById("btn-toggle-msg-unread")?.addEventListener("click", () => this.toggleCurrentReadState());
    document.getElementById("btn-toggle-msg-flag")?.addEventListener("click", () => this.toggleCurrentFlagState());
    document.getElementById("btn-dark-reader")?.addEventListener("click", () => this.toggleReadingPaneDarkMode());
  },

  isGlobalSearch: false,
  previousFolderBeforeSearch: null,
  previousPstBeforeSearch: null,
  _detailRequestSeq: 0,

  resetState() {
    this.isGlobalSearch = false;
    this.searchQuery = "";
    this.previousFolderBeforeSearch = null;
    this.currentFolder = null;
    this.currentPstPath = null;
    this.currentPage = 1;
    this.filterType = "all";
    this.messages = [];
    this.selectedMessage = null;
    this.selectedMessageDetail = null;
    this.selectedMsgIndex = null;
    this.selectedMsgDom = null;
    const searchInput = document.getElementById("global-search-input");
    if (searchInput) searchInput.value = "";
    document.querySelectorAll(".filter-tab-btn").forEach(b => {
      b.classList.toggle("active", (b.dataset.filter || "all") === "all");
    });
    this.clearReadingPane();
  },

  async selectFolder(folderPath, folderName = null, autoSelectFirst = true, pstPath = null) {
    this.isGlobalSearch = false;
    this.searchQuery = "";
    const searchInput = document.getElementById("global-search-input");
    if (searchInput) searchInput.value = "";

    this.currentFolder = folderPath;
    this.currentPstPath = pstPath;
    this.currentPage = 1;
    this.selectedMessage = null;
    this.selectedMessageDetail = null;
    this.selectedMsgIndex = null;

    // Update folder title
    const titleEl = document.getElementById("current-folder-title");
    if (titleEl) titleEl.textContent = folderName || folderPath.split("/").pop();

    this.clearReadingPane();
    await this.loadMessages(autoSelectFirst);
  },

  async openSpecificMessage(folderPath, msgIndex, pstPath = null) {
    App.switchView("mail");
    await this.selectFolder(folderPath, folderPath.split("/").pop(), false, pstPath);
    this._detailRequestSeq++;
    const reqId = this._detailRequestSeq;
    this.renderReadingPaneLoading();
    try {
      const detail = await API.getMessageDetail(folderPath, msgIndex, pstPath);
      if (reqId !== this._detailRequestSeq) return;
      this.selectedMessage = detail;
      this.selectedMessageDetail = detail;
      const idxInList = this.messages.findIndex(m => m.msg_index === msgIndex && m.folder_path === folderPath);
      this.selectedMsgIndex = idxInList >= 0 ? idxInList : null;
      if (this.selectedMsgIndex !== null) {
        const found = document.querySelector(`.mail-item[data-idx="${this.selectedMsgIndex}"]`);
        if (found) {
          document.querySelectorAll(".mail-item").forEach(el => el.classList.remove("selected"));
          found.classList.add("selected");
          this.selectedMsgDom = found;
        }
      }
      this.renderReadingPane(detail);
    } catch (err) {
      if (reqId !== this._detailRequestSeq) return;
      this.renderReadingPaneError(err.message);
    }
  },

  async searchGlobal(query, resetPage = true) {
    if (!query || !query.trim()) {
      this.clearSearch();
      return;
    }

    if (!this.isGlobalSearch && this.currentFolder) {
      this.previousFolderBeforeSearch = this.currentFolder;
      this.previousPstBeforeSearch = this.currentPstPath;
    }
    this.isGlobalSearch = true;
    this.searchQuery = query.trim();
    if (resetPage) {
      this.currentPage = 1;
    }
    this.selectedMessage = null;
    this.selectedMsgIndex = null;

    // Update folder title header in UI
    const titleEl = document.getElementById("current-folder-title");
    if (titleEl) {
      titleEl.innerHTML = `
        <span style="display: flex; align-items: center; justify-content: space-between; width: 100%;">
          <span>Search: &ldquo;${this.escapeHtml(this.searchQuery)}&rdquo;</span>
          <button class="btn-secondary" style="font-size: 11px; padding: 2px 8px; font-weight: normal; margin-left: 8px;" onclick="MailView.clearSearch()">Clear &times;</button>
        </span>
      `;
    }

    const listContainer = document.getElementById("mail-items-list");
    if (!listContainer) return;

    listContainer.innerHTML = `
      <div class="state-container">
        <div class="spinner" style="width: 24px; height: 24px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 12px;"></div>
        <div class="state-title">Searching all folders for &ldquo;${this.escapeHtml(this.searchQuery)}&rdquo;...</div>
      </div>
    `;

    try {
      const data = await API.search({
        query: this.searchQuery,
        page: this.currentPage,
        pageSize: this.pageSize
      });

      this.messages = data.results || [];
      this.totalPages = data.total_pages || 1;

      const countEl = document.getElementById("current-folder-count");
      if (countEl) {
        countEl.textContent = `${(data.total || 0).toLocaleString()} result${data.total === 1 ? '' : 's'}`;
      }

      this.renderMessageList();
      listContainer.scrollTop = 0;

      if (this.messages.length > 0 && window.innerWidth > 768) {
        this.selectMessage(this.messages[0], 0);
      } else if (this.messages.length === 0) {
        this.clearReadingPane();
      }
    } catch (err) {
      console.error("Global search error:", err);
      listContainer.innerHTML = `
        <div class="state-container">
          <div class="state-title" style="color: #d13438;">Search Failed</div>
          <div class="state-subtitle">${this.escapeHtml(err.message || "Unknown error")}</div>
          <button class="btn-secondary" style="margin-top: 12px;" onclick="MailView.searchGlobal(MailView.searchQuery, false)">Retry</button>
        </div>
      `;
    }
  },

  clearSearch() {
    this.isGlobalSearch = false;
    this.searchQuery = "";
    const searchInput = document.getElementById("global-search-input");
    if (searchInput) searchInput.value = "";

    const targetFolder = this.previousFolderBeforeSearch || "Top of Outlook data file/Archive";
    this.selectFolder(targetFolder, targetFolder.split("/").pop(), true, this.previousPstBeforeSearch || null);
  },

  async loadMessages(autoSelectFirst = true) {
    if (this.isGlobalSearch && this.searchQuery) {
      await this.searchGlobal(this.searchQuery, false);
      return;
    }

    if (!this.currentFolder) return;

    const listContainer = document.getElementById("mail-items-list");
    if (!listContainer) return;

    listContainer.innerHTML = `
      <div class="state-container">
        <div class="spinner" style="width: 24px; height: 24px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 12px;"></div>
        <div class="state-title">Loading messages...</div>
      </div>
    `;

    try {
      const data = await API.getMessages({
        folderPath: this.currentFolder,
        pstPath: this.currentPstPath,
        page: this.currentPage,
        pageSize: this.pageSize,
        sortBy: this.sortBy,
        sortDir: this.sortDir,
        filterType: this.filterType,
        searchQuery: this.searchQuery
      });

      this.messages = data.messages || [];
      this.totalPages = data.total_pages || 1;

      // Update count badge
      const countEl = document.getElementById("current-folder-count");
      if (countEl) {
        countEl.textContent = `${data.total.toLocaleString()} message${data.total === 1 ? '' : 's'}`;
      }

      this.renderMessageList();
      listContainer.scrollTop = 0;

      // If we have messages and none selected, automatically select first message
      if (autoSelectFirst && this.messages.length > 0 && window.innerWidth > 768) {
        this.selectMessage(this.messages[0], 0);
      }
    } catch (err) {
      console.error("Error loading messages:", err);
      listContainer.innerHTML = `
        <div class="state-container">
          <div class="state-title" style="color: #d13438;">Failed to load messages</div>
          <div class="state-subtitle">${this.escapeHtml(err.message || "Unknown error")}</div>
          <button class="btn-secondary" style="margin-top: 12px;" onclick="MailView.loadMessages()">Retry</button>
        </div>
      `;
    }
  },

  renderMessageList() {
    const listContainer = document.getElementById("mail-items-list");
    if (!listContainer) return;

    if (!this.messages || this.messages.length === 0) {
      listContainer.innerHTML = `
        <div class="state-container">
          <svg class="state-icon" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <rect x="2" y="4" width="20" height="16" rx="2"></rect>
            <path d="M22 6l-10 7L2 6"></path>
          </svg>
          <div class="state-title">No messages found</div>
          <div class="state-subtitle">${this.searchQuery ? "No messages match your search query." : "This folder is empty."}</div>
        </div>
      `;
      return;
    }

    listContainer.innerHTML = "";

    this.messages.forEach((msg, idx) => {
      const itemEl = document.createElement("div");
      itemEl.className = `mail-item ${!msg.is_read ? 'unread' : ''}`;
      itemEl.dataset.idx = idx;

      const avatarColor = this.getAvatarColor(msg.sender_name || msg.sender_email || "Outlook");
      const initials = this.getInitials(msg.sender_name || msg.sender_email || "OL");
      const formattedDate = this.formatSmartDate(msg.timestamp, msg.date_str);
      const folderBadge = (this.isGlobalSearch && msg.folder_path) ? msg.folder_path.split("/").pop() : "";
      const pstBadge = (this.isGlobalSearch && (App.enabledCount > 1) && msg.pst_path)
        ? msg.pst_path.split(/[\\/]/).pop().replace(/\.(pst|ost)$/i, "")
        : "";

      const displaySubject = (this.isGlobalSearch && msg.match_subject) ? msg.match_subject : this.escapeHtml(msg.subject || '(No Subject)');
      const displaySnippet = (this.isGlobalSearch && msg.match_snippet) ? msg.match_snippet : this.escapeHtml(msg.snippet || '');

      itemEl.innerHTML = `
        <div class="mail-item-avatar" style="background-color: ${avatarColor};">
          ${initials}
        </div>
        <div class="mail-item-content">
          <div class="mail-item-top">
            <span class="mail-item-sender" title="${this.escapeHtml(msg.sender_name || msg.sender_email || 'Unknown')}">
              ${this.escapeHtml(msg.sender_name || msg.sender_email || 'Unknown')}
            </span>
            <span class="mail-item-date">${formattedDate}</span>
          </div>
          <div class="mail-item-subject" title="${this.escapeHtml(msg.subject || '(No Subject)')}">
            ${pstBadge ? `<span class="recipient-chip" style="font-size: 10px; padding: 1px 4px; color: var(--reading-meta-label); margin-right: 4px;">${this.escapeHtml(pstBadge)}</span>` : ''}
            ${folderBadge ? `<span class="recipient-chip" style="font-size: 10px; padding: 1px 4px; color: var(--accent-blue); margin-right: 4px;">${this.escapeHtml(folderBadge)}</span>` : ''}
            ${displaySubject}
          </div>
          <div class="mail-item-snippet">
            ${displaySnippet}
          </div>
          <div class="mail-item-badges">
            ${msg.has_attachments ? `
              <span class="mail-badge-icon" title="${msg.num_attachments} Attachment(s)">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                  <path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48"></path>
                </svg>
              </span>
            ` : ''}
            ${msg.is_flagged ? `
              <span class="mail-badge-icon" style="color: #d13438;" title="Flagged">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor">
                  <path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"></path>
                  <line x1="4" y1="22" x2="4" y2="15" stroke="currentColor" stroke-width="2"></line>
                </svg>
              </span>
            ` : ''}
          </div>
        </div>
        <div class="mail-item-actions">
          <button class="mail-action-btn" title="${msg.is_read ? 'Mark as unread' : 'Mark as read'}" onclick="event.stopPropagation(); MailView.toggleRead(${idx});">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <circle cx="12" cy="12" r="4"></circle>
            </svg>
          </button>
          <button class="mail-action-btn" title="Flag message" onclick="event.stopPropagation(); MailView.toggleFlag(${idx});">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="${msg.is_flagged ? '#d13438' : 'none'}" stroke="currentColor" stroke-width="2">
              <path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"></path>
              <line x1="4" y1="22" x2="4" y2="15"></line>
            </svg>
          </button>
        </div>
      `;

      itemEl.addEventListener("click", () => this.selectMessage(msg, idx, itemEl));
      listContainer.appendChild(itemEl);
    });

    // Add pagination controls at bottom if totalPages > 1
    if (this.totalPages > 1) {
      const pagEl = document.createElement("div");
      pagEl.style.padding = "12px 16px";
      pagEl.style.display = "flex";
      pagEl.style.alignItems = "center";
      pagEl.style.justifyContent = "space-between";
      pagEl.style.borderTop = "1px solid var(--mail-item-border)";
      pagEl.style.background = "var(--sidebar-bg)";
      pagEl.style.fontSize = "12px";

      pagEl.innerHTML = `
        <button class="btn-secondary" ${this.currentPage <= 1 ? 'disabled' : ''} style="padding: 4px 10px; font-size: 11px;">&larr; Prev</button>
        <span>Page ${this.currentPage} of ${this.totalPages}</span>
        <button class="btn-secondary" ${this.currentPage >= this.totalPages ? 'disabled' : ''} style="padding: 4px 10px; font-size: 11px;">Next &rarr;</button>
      `;

      const [prevBtn, , nextBtn] = pagEl.children;
      prevBtn.onclick = () => {
        if (this.currentPage > 1) {
          this.currentPage--;
          this.loadMessages();
        }
      };
      nextBtn.onclick = () => {
        if (this.currentPage < this.totalPages) {
          this.currentPage++;
          this.loadMessages();
        }
      };

      listContainer.appendChild(pagEl);
    }
  },

  async selectMessage(msg, idx, domEl = null) {
    this.selectedMsgIndex = idx;
    this.selectedMessage = msg;
    const reqId = ++this._detailRequestSeq;

    // Highlight selected item
    document.querySelectorAll(".mail-item").forEach(el => el.classList.remove("selected"));
    if (domEl) {
      domEl.classList.add("selected");
      this.selectedMsgDom = domEl;
    } else {
      const found = document.querySelector(`.mail-item[data-idx="${idx}"]`);
      if (found) {
        found.classList.add("selected");
        this.selectedMsgDom = found;
      }
    }

    // Mark as read in local UI
    if (!msg.is_read) {
      msg.is_read = true;
      if (this.selectedMsgDom) this.selectedMsgDom.classList.remove("unread");
      API.toggleRead(msg.folder_path, msg.msg_index, true, msg.pst_path || this.currentPstPath).catch(() => {});
    }

    // Render loading state in reading pane
    this.renderReadingPaneLoading();

    try {
      const detail = await API.getMessageDetail(msg.folder_path, msg.msg_index, msg.pst_path || this.currentPstPath);
      if (reqId !== this._detailRequestSeq) return;
      this.selectedMessageDetail = detail;
      this.renderReadingPane(detail);
    } catch (err) {
      if (reqId !== this._detailRequestSeq) return;
      console.error("Error loading message detail:", err);
      this.renderReadingPaneError(err.message);
    }
  },

  renderReadingPaneLoading() {
    const pane = document.getElementById("reading-pane-content");
    if (!pane) return;

    pane.innerHTML = `
      <div class="state-container" style="height: 400px;">
        <div class="spinner" style="width: 32px; height: 32px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 16px;"></div>
        <div class="state-title">Loading message content...</div>
      </div>
    `;
  },

  renderReadingPaneError(errMsg) {
    const pane = document.getElementById("reading-pane-content");
    if (!pane) return;

    pane.innerHTML = `
      <div class="state-container" style="height: 400px;">
        <div class="state-title" style="color: #d13438;">Error loading message</div>
        <div class="state-subtitle">${this.escapeHtml(errMsg || "Failed to parse message from PST.")}</div>
      </div>
    `;
  },

  clearReadingPane() {
    const pane = document.getElementById("reading-pane-content");
    if (!pane) return;

    pane.innerHTML = `
      <div class="state-container" style="height: 100%;">
        <svg class="state-icon" width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.2">
          <path d="M4 4h16c1.1 0 2 .9 2 2v12c0 1.1-.9 2-2 2H4c-1.1 0-2-.9-2-2V6c0-1.1.9-2 2-2z"></path>
          <polyline points="22,6 12,13 2,6"></polyline>
        </svg>
        <div class="state-title" style="font-size: 18px; margin-top: 12px;">Select an item to read</div>
        <div class="state-subtitle">Nothing is selected. Click on an email in the list to preview it here.</div>
      </div>
    `;
  },

  renderReadingPane(detail) {
    const pane = document.getElementById("reading-pane-content");
    if (!pane) return;

    const avatarColor = this.getAvatarColor(detail.sender_name || detail.sender_email || "Outlook");
    const initials = this.getInitials(detail.sender_name || detail.sender_email || "OL");
    const fullDate = this.formatFullDateTime(detail.timestamp, detail.date_str);

    // Build collapsible recipients drawer
    const recipientsHtml = this.buildRecipientsHtml(detail);

    // Build attachments tray
    let attachmentsHtml = "";
    if (detail.attachments && detail.attachments.length > 0) {
      this.currentAttachments = detail.attachments;
      const nonInline = detail.attachments; // display all attachments
      attachmentsHtml = `
        <div class="attachments-tray">
          <div class="attachments-tray-header">
            <span>
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align: -2px; margin-right: 4px;">
                <path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48"></path>
              </svg>
              Attachments (${nonInline.length})
            </span>
            ${nonInline.length > 1 ? `
              <a href="/api/attachments/zip?folder_path=${encodeURIComponent(detail.folder_path)}&msg_index=${detail.msg_index}${detail.pst_path ? '&pst_path=' + encodeURIComponent(detail.pst_path) : ''}" class="btn-secondary" style="padding: 2px 8px; font-size: 11px; text-decoration: none; color: inherit;">
                Download All (.ZIP)
              </a>
            ` : ''}
          </div>
          <div class="attachments-grid">
            ${nonInline.map(att => {
              return `
                <div class="attachment-card" style="cursor: pointer;" onclick="MailView.openAttachmentByIndex(${att.att_index})">
                  <div class="attachment-icon">
                    ${this.getFileIconSvg(att.extension, att.is_image, att.is_pdf)}
                  </div>
                  <div class="attachment-meta">
                    <div class="attachment-name" title="${this.escapeHtml(att.filename)}">${this.escapeHtml(att.filename)}</div>
                    <div class="attachment-size">${att.formatted_size}</div>
                  </div>
                  <div class="attachment-actions">
                    <button class="attachment-btn" title="Preview" onclick="event.stopPropagation(); MailView.openAttachmentByIndex(${att.att_index})">
                      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"></path>
                        <circle cx="12" cy="12" r="3"></circle>
                      </svg>
                    </button>
                    <a href="${att.download_url}" class="attachment-btn" title="Download" onclick="event.stopPropagation();" download>
                      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                        <polyline points="7 10 12 15 17 10"></polyline>
                        <line x1="12" y1="15" x2="12" y2="3"></line>
                      </svg>
                    </a>
                  </div>
                </div>
              `;
            }).join("")}
          </div>
        </div>
      `;
    }

    pane.innerHTML = `
      <div class="reading-content-scroll">
        <h1 class="reading-subject">${this.escapeHtml(detail.subject || '(No Subject)')}</h1>

        <div class="reading-header-block">
          <div class="reading-sender-avatar" style="background-color: ${avatarColor};">
            ${initials}
          </div>
          <div class="reading-header-details">
            <div class="reading-sender-line">
              <div>
                <span class="reading-sender-name">${this.escapeHtml(detail.sender_name || detail.sender_email || 'Unknown')}</span>
                ${detail.sender_email ? `<span class="reading-sender-email">&lt;${this.escapeHtml(detail.sender_email)}&gt;</span>` : ''}
              </div>
              <span class="reading-timestamp">${fullDate}</span>
            </div>
            <div class="reading-recipients-container">
              ${recipientsHtml}
            </div>
          </div>
        </div>

        ${attachmentsHtml}

        <div class="email-body-container" id="email-body-box">
          <iframe id="email-body-frame" class="email-body-iframe" sandbox="allow-same-origin allow-popups" title="Email Content"></iframe>
        </div>
      </div>
    `;

    // Render HTML inside iframe for total CSS isolation
    setTimeout(() => {
      const frame = document.getElementById("email-body-frame");
      if (frame) {
        const doc = frame.contentDocument || frame.contentWindow.document;
        doc.open();

        const isDark = document.documentElement.getAttribute("data-theme") === "dark";
        const emailHtml = detail.body_html || `<pre style="font-family: Segoe UI, sans-serif; white-space: pre-wrap;">${this.escapeHtml(detail.body_text || '(Empty message body)')}</pre>`;

        const iframeContent = `
          <!DOCTYPE html>
          <html>
            <head>
              <meta charset="utf-8">
              <base target="_blank">
              <style>
                body {
                  font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, Roboto, sans-serif;
                  font-size: 14px;
                  line-height: 1.5;
                  color: ${isDark ? '#f3f2f1' : '#201f1e'};
                  background-color: ${isDark ? '#252423' : '#ffffff'};
                  margin: 12px;
                  word-break: break-word;
                }
                img { max-width: 100%; height: auto; }
                table { max-width: 100%; border-collapse: collapse; }
                a { color: #0078d4; text-decoration: underline; }
                blockquote { border-left: 3px solid #0078d4; padding-left: 12px; margin-left: 0; color: #605e5c; }
              </style>
            </head>
            <body>
              ${emailHtml}
            </body>
          </html>
        `;

        doc.write(iframeContent);
        doc.close();

        // Dynamically adjust iframe height
        setTimeout(() => {
          try {
            const bodyHeight = doc.body.scrollHeight || doc.documentElement.scrollHeight;
            frame.style.height = `${Math.max(400, bodyHeight + 30)}px`;
          } catch (e) {}
        }, 150);
      }
    }, 50);
  },

  openAttachmentByIndex(attIndex) {
    if (!this.currentAttachments || this.currentAttachments.length === 0) return;
    const att = this.currentAttachments.find(a => a.att_index === attIndex) || this.currentAttachments[attIndex];
    if (!att) return;
    this.previewAttachment(att.preview_url, att.filename, att.extension, att.formatted_size, att.download_url);
  },

  previewZoom: 1.0,
  previewRotation: 0,
  currentPreviewUrl: "",

  previewAttachment(previewUrl, filename, ext, formattedSize, downloadUrl = null) {
    let rawUrl = previewUrl || "";
    try {
      if (rawUrl.startsWith("%2F") || rawUrl.includes("%3F")) {
        rawUrl = decodeURIComponent(rawUrl);
      }
    } catch (e) {}

    this.currentPreviewUrl = rawUrl;
    this.previewZoom = 1.0;
    this.previewRotation = 0;

    const modal = document.getElementById("attachment-preview-modal");
    const titleEl = document.getElementById("preview-modal-title");
    const iconEl = document.getElementById("preview-modal-icon");
    const sizeEl = document.getElementById("preview-modal-size");
    const container = document.getElementById("preview-content-container");
    const downloadBtn = document.getElementById("preview-modal-download");
    const newTabBtn = document.getElementById("preview-newtab-btn");
    const imgTools = document.getElementById("preview-image-tools");
    const hintEl = document.getElementById("preview-footer-hint");

    if (!modal || !container) return;

    titleEl.textContent = filename || "Attachment Preview";
    titleEl.title = filename || "";
    if (sizeEl) sizeEl.textContent = formattedSize || "";

    const lowerExt = (ext || "").toLowerCase();
    const isImage = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "tif", "tiff"].includes(lowerExt);
    const isPdf = lowerExt === "pdf";
    const isDoc = ["doc", "docx", "dot", "dotx", "rtf", "odt", "wps"].includes(lowerExt);
    const isPpt = ["ppt", "pptx", "pps", "ppsx", "pot", "potx", "odp"].includes(lowerExt);
    const isXls = ["xls", "xlsx", "xlsm", "xlsb", "ods", "csv", "tsv"].includes(lowerExt);
    const isVisio = ["vsd", "vsdx"].includes(lowerExt);
    const isOfficeDoc = isDoc || isPpt || isXls || isVisio;
    const isAudio = ["mp3", "wav", "m4a", "ogg", "flac", "aac"].includes(lowerExt);
    const isVideo = ["mp4", "webm", "mov", "mkv", "avi"].includes(lowerExt);
    const isText = ["txt", "log", "json", "xml", "html", "htm", "sql", "sh", "py", "md", "ini", "cfg", "yml", "yaml", "vcf", "ics"].includes(lowerExt);

    if (iconEl) iconEl.innerHTML = this.getFileIconSvg(ext, isImage, isPdf);

    const directDownloadUrl = downloadUrl || (rawUrl ? rawUrl.replace("&inline=1", "") : "#");
    downloadBtn.href = directDownloadUrl;
    downloadBtn.download = filename || "download";

    if (newTabBtn) {
      newTabBtn.href = rawUrl.includes("&inline=1") ? rawUrl : `${rawUrl}&inline=1`;
      newTabBtn.style.display = "inline-flex";
    }

    if (imgTools) {
      imgTools.style.display = isImage ? "flex" : "none";
      this.updateZoomLabel();
    }

    if (isImage) {
      if (hintEl) hintEl.textContent = "Controls: Use Zoom +/- and Rotate buttons or mouse scroll wheel to zoom.";
      container.innerHTML = `
        <div class="preview-img-container" id="preview-img-wrapper" onwheel="MailView.handleImageWheel(event)">
          <img id="preview-image-el" class="preview-img-element" src="${rawUrl}" alt="${this.escapeHtml(filename)}" draggable="false">
        </div>
      `;
    } else if (isPdf) {
      if (hintEl) hintEl.textContent = "Tip: Click 'Open in New Tab' to view the PDF in full-screen mode.";
      container.innerHTML = `
        <iframe src="${rawUrl}#toolbar=1&navpanes=1" style="width: 100%; height: 100%; border: none; background: #525659;" title="${this.escapeHtml(filename)}"></iframe>
      `;
    } else if (isOfficeDoc) {
      const officeTypeLabel = isDoc ? "Word Document" : (isPpt ? "PowerPoint Presentation" : (isVisio ? "Visio Drawing" : "Excel Spreadsheet"));
      const useHtmlPreview = (typeof App !== "undefined" && App.officePreviewMode === "html");
      const previewEndpoint = useHtmlPreview
        ? rawUrl.replace("/api/attachment?", "/api/attachment/preview-html?")
        : `${rawUrl.replace("/api/attachment?", "/api/attachment/render-pdf?")}#toolbar=1&navpanes=1`;
      const sandboxAttr = useHtmlPreview ? 'sandbox="allow-same-origin"' : '';
      if (newTabBtn) {
        newTabBtn.href = previewEndpoint;
      }
      if (hintEl) {
        hintEl.textContent = `${officeTypeLabel} rendered for preview. Click 'Open in New Tab' for full-screen mode.`;
      }
      container.innerHTML = `
        <div style="width: 100%; height: 100%; position: relative; background: #525659; display: flex; flex-direction: column;">
          <div id="office-preview-spinner" style="position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; background: #252423; color: #fff; z-index: 10;">
            <div class="spinner" style="width: 36px; height: 36px; border: 3px solid rgba(255,255,255,0.2); border-top-color: #0078d4; border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 14px;"></div>
            <div style="font-size: 15px; font-weight: 600; margin-bottom: 6px;">Rendering ${officeTypeLabel}...</div>
            <div style="font-size: 12px; color: #a19f9d;">Preparing in-browser view for ${this.escapeHtml(filename)}</div>
          </div>
          <iframe id="office-preview-iframe" ${sandboxAttr} src="${previewEndpoint}" style="width: 100%; height: 100%; border: none; background: ${useHtmlPreview ? '#ffffff' : '#525659'};" title="${this.escapeHtml(filename)}" onload="const s=document.getElementById('office-preview-spinner'); if(s) s.style.display='none';"></iframe>
        </div>
      `;
    } else if (isAudio) {
      if (hintEl) hintEl.textContent = "Audio player preview.";
      container.innerHTML = `
        <div style="width: 100%; height: 100%; display: flex; flex-direction: column; align-items: center; justify-content: center; background: #1e1e1e; color: #fff; padding: 20px;">
          <div style="margin-bottom: 20px;">${this.getFileIconSvg(ext, false, false)}</div>
          <h3 style="margin-bottom: 16px;">${this.escapeHtml(filename)}</h3>
          <audio controls autoplay src="${rawUrl}" style="width: 80%; max-width: 500px;"></audio>
        </div>
      `;
    } else if (isVideo) {
      if (hintEl) hintEl.textContent = "Video player preview.";
      container.innerHTML = `
        <div style="width: 100%; height: 100%; display: flex; align-items: center; justify-content: center; background: #000;">
          <video controls autoplay src="${rawUrl}" style="max-width: 100%; max-height: 100%; outline: none;"></video>
        </div>
      `;
    } else if (isText) {
      if (hintEl) hintEl.textContent = "Text / Code file preview.";
      container.innerHTML = `
        <div style="width: 100%; height: 100%; display: flex; align-items: center; justify-content: center; color: #fff; background: #1e1e1e;">
          <div class="spinner" style="width: 24px; height: 24px; border: 2px solid rgba(255,255,255,0.2); border-top-color: #0078d4; border-radius: 50%; animation: spin 0.8s linear infinite; margin-right: 10px;"></div>
          <span>Loading text preview...</span>
        </div>
      `;
      fetch(rawUrl)
        .then(res => res.text())
        .then(text => {
          container.innerHTML = `
            <div style="width: 100%; height: 100%; overflow: auto; padding: 16px; background: #1e1e1e; box-sizing: border-box;">
              <pre style="margin: 0; font-family: 'Consolas', 'Courier New', monospace; font-size: 13px; line-height: 1.45; color: #d4d4d4; white-space: pre-wrap; word-wrap: break-word; user-select: text;">${this.escapeHtml(text.slice(0, 500000))}</pre>
            </div>
          `;
        })
        .catch(err => {
          container.innerHTML = `
            <div style="padding: 40px; text-align: center; color: #d4d4d4;">
              <p>Unable to load text preview directly.</p>
              <a href="${directDownloadUrl}" class="btn-primary" download>Download File</a>
            </div>
          `;
        });
    } else {
      if (hintEl) hintEl.textContent = "File preview not supported directly in browser. Please download to view.";
      container.innerHTML = `
        <div style="text-align: center; padding: 40px; color: #ffffff; display: flex; flex-direction: column; align-items: center; justify-content: center; height: 100%;">
          <div style="margin-bottom: 16px; transform: scale(1.4);">${this.getFileIconSvg(ext, false, false)}</div>
          <h3 style="margin-bottom: 8px; color: #ffffff;">${this.escapeHtml(filename)}</h3>
          <p style="color: #a19f9d; font-size: 13px; margin-bottom: 24px;">${formattedSize || ''} • ${ext ? ext.toUpperCase() : 'File'}</p>
          <a href="${directDownloadUrl}" class="btn-primary" style="display: inline-flex; align-items: center; gap: 8px; padding: 10px 24px; font-size: 14px; text-decoration: none;" download>
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="7 10 12 15 17 10"></polyline><line x1="12" y1="15" x2="12" y2="3"></line></svg>
            Download ${this.escapeHtml(filename)}
          </a>
        </div>
      `;
    }

    modal.style.display = "flex";
  },

  zoomPreview(delta) {
    this.previewZoom = Math.max(0.2, Math.min(5.0, this.previewZoom + delta));
    this.applyImageTransform();
    this.updateZoomLabel();
  },

  resetPreviewZoom() {
    this.previewZoom = 1.0;
    this.previewRotation = 0;
    this.applyImageTransform();
    this.updateZoomLabel();
  },

  rotatePreview() {
    this.previewRotation = (this.previewRotation + 90) % 360;
    this.applyImageTransform();
  },

  handleImageWheel(e) {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    const delta = e.deltaY < 0 ? 0.15 : -0.15;
    this.zoomPreview(delta);
  },

  applyImageTransform() {
    const img = document.getElementById("preview-image-el");
    if (img) {
      img.style.transform = `scale(${this.previewZoom}) rotate(${this.previewRotation}deg)`;
    }
  },

  updateZoomLabel() {
    const label = document.getElementById("preview-zoom-label");
    if (label) {
      label.textContent = `${Math.round(this.previewZoom * 100)}%`;
    }
  },

  downloadEML() {
    if (!this.selectedMessage) return;
    const pstQ = (this.selectedMessageDetail?.pst_path || this.selectedMessage.pst_path || this.currentPstPath);
    const pstSuffix = pstQ ? `&pst_path=${encodeURIComponent(pstQ)}` : '';
    const url = `/api/messages/eml?folder_path=${encodeURIComponent(this.selectedMessage.folder_path)}&msg_index=${this.selectedMessage.msg_index}${pstSuffix}`;
    window.location.href = url;
  },

  showRawHeadersModal() {
    if (!this.selectedMessageDetail) return;
    const modal = document.getElementById("raw-headers-modal");
    const contentEl = document.getElementById("raw-headers-content");
    if (!modal || !contentEl) return;

    contentEl.textContent = this.selectedMessageDetail.transport_headers || "No transport headers available for this message.";
    modal.style.display = "flex";
  },

  sanitizeHtmlForPrint(rawHtml) {
    if (!rawHtml) return "";
    try {
      const parser = new DOMParser();
      const doc = parser.parseFromString(rawHtml, "text/html");
      doc.querySelectorAll("script, iframe, object, embed, form, meta[http-equiv]").forEach(el => el.remove());
      doc.querySelectorAll("*").forEach(el => {
        for (const attr of Array.from(el.attributes)) {
          const name = attr.name.toLowerCase();
          const val = (attr.value || "").trim().toLowerCase();
          if (name.startsWith("on") || ((name === "href" || name === "src" || name === "xlink:href") && (val.startsWith("javascript:") || val.startsWith("vbscript:") || val.startsWith("data:text/html")))) {
            el.removeAttribute(attr.name);
          }
        }
      });
      return doc.body ? doc.body.innerHTML : "";
    } catch (e) {
      return this.escapeHtml(rawHtml);
    }
  },

  printMessage() {
    if (!this.selectedMessageDetail) {
      App.showToast("Please select an email to print.");
      return;
    }

    const detail = this.selectedMessageDetail;
    const fullDate = this.formatFullDateTime(detail.timestamp, detail.date_str);
    const fromStr = detail.sender_email 
      ? `${detail.sender_name || ''} <${detail.sender_email}>` 
      : (detail.sender_name || 'Unknown');

    let toStr = this.escapeHtml(detail.to_display || "");
    let ccStr = this.escapeHtml(detail.cc_display || "");

    if (detail.recipients && detail.recipients.length > 0) {
      const toList = detail.recipients.filter(r => r.type === "to");
      const ccList = detail.recipients.filter(r => r.type === "cc");
      const formatRecip = (r) => r.email
        ? `${this.escapeHtml(r.name || '')} &lt;${this.escapeHtml(r.email)}&gt;`
        : this.escapeHtml(r.name || '');
      if (toList.length > 0) {
        toStr = toList.map(formatRecip).join("; ");
      }
      if (ccList.length > 0) {
        ccStr = ccList.map(formatRecip).join("; ");
      }
    }

    let attachmentsStr = "";
    if (detail.attachments && detail.attachments.length > 0) {
      attachmentsStr = detail.attachments.map(a => `${a.filename} (${a.formatted_size})`).join(", ");
    }

    const emailBodyHtml = detail.body_html
      ? this.sanitizeHtmlForPrint(detail.body_html)
      : `<pre style="font-family: inherit; white-space: pre-wrap;">${this.escapeHtml(detail.body_text || '')}</pre>`;

    const printHtml = `
      <!DOCTYPE html>
      <html>
        <head>
          <meta charset="utf-8">
          <title>${this.escapeHtml(detail.subject || 'Print Email')}</title>
          <style>
            @media print {
              @page {
                margin: 12mm 15mm;
                size: auto;
              }
              body {
                -webkit-print-color-adjust: exact !important;
                print-color-adjust: exact !important;
              }
            }
            body {
              font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, Roboto, Helvetica, Arial, sans-serif;
              color: #201f1e;
              background: #ffffff;
              margin: 0;
              padding: 24px;
              font-size: 13px;
              line-height: 1.5;
            }
            .print-header-banner {
              display: flex;
              align-items: center;
              gap: 8px;
              margin-bottom: 12px;
              color: #0078d4;
              font-size: 15px;
              font-weight: 600;
            }
            .print-subject {
              font-size: 20px;
              font-weight: 700;
              color: #201f1e;
              margin: 0 0 16px 0;
              line-height: 1.3;
              border-bottom: 2px solid #0078d4;
              padding-bottom: 8px;
            }
            .print-meta-table {
              width: 100%;
              border-collapse: collapse;
              margin-bottom: 16px;
              font-size: 13px;
            }
            .print-meta-table td {
              padding: 3px 0;
              vertical-align: top;
            }
            .print-meta-label {
              width: 65px;
              font-weight: 600;
              color: #605e5c;
            }
            .print-meta-value {
              color: #201f1e;
            }
            .print-attachments {
              margin-top: 6px;
              padding-top: 8px;
              border-top: 1px dashed #d2d0ce;
              font-size: 12px;
              color: #605e5c;
            }
            .print-body {
              margin-top: 20px;
              padding-top: 12px;
              border-top: 1px solid #edebe9;
              word-break: break-word;
            }
            img { max-width: 100%; height: auto; }
            table { max-width: 100%; border-collapse: collapse; }
            a { color: #0078d4; text-decoration: underline; }
          </style>
        </head>
        <body>
          <div class="print-header-banner">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="#0078d4"><path d="M20 4H4c-1.1 0-1.99.9-1.99 2L2 18c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2zm0 4l-8 5-8-5V6l8 5 8-5v2z"/></svg>
            <span>Microsoft Outlook</span>
          </div>
          <h1 class="print-subject">${this.escapeHtml(detail.subject || '(No Subject)')}</h1>
          <table class="print-meta-table">
            <tr>
              <td class="print-meta-label">From:</td>
              <td class="print-meta-value"><strong>${this.escapeHtml(fromStr)}</strong></td>
            </tr>
            <tr>
              <td class="print-meta-label">Sent:</td>
              <td class="print-meta-value">${this.escapeHtml(fullDate)}</td>
            </tr>
            <tr>
              <td class="print-meta-label">To:</td>
              <td class="print-meta-value">${toStr || 'Undisclosed recipients'}</td>
            </tr>
            ${ccStr ? `
            <tr>
              <td class="print-meta-label">Cc:</td>
              <td class="print-meta-value">${ccStr}</td>
            </tr>` : ''}
          </table>
          ${attachmentsStr ? `
          <div class="print-attachments">
            <strong>Attachments (${detail.attachments.length}):</strong> ${this.escapeHtml(attachmentsStr)}
          </div>` : ''}
          <div class="print-body">
            ${emailBodyHtml}
          </div>
        </body>
      </html>
    `;

    // Remove old print frame if exists
    let printFrame = document.getElementById("print-document-iframe");
    if (printFrame) printFrame.remove();

    // Create new hidden sandboxed iframe (scripts blocked, same-origin + modals allowed for print)
    printFrame = document.createElement("iframe");
    printFrame.id = "print-document-iframe";
    printFrame.setAttribute("sandbox", "allow-same-origin allow-modals");
    printFrame.style.position = "fixed";
    printFrame.style.right = "0";
    printFrame.style.bottom = "0";
    printFrame.style.width = "0";
    printFrame.style.height = "0";
    printFrame.style.border = "0";
    document.body.appendChild(printFrame);

    const doc = printFrame.contentDocument || printFrame.contentWindow.document;
    doc.open();
    doc.write(printHtml);
    doc.close();

    // Trigger print after resources settle
    setTimeout(() => {
      try {
        printFrame.contentWindow.focus();
        printFrame.contentWindow.print();
      } catch (err) {
        console.warn("Iframe print fallback to popup window:", err);
        // Fallback popup window
        const printWin = window.open("", "_blank", "width=850,height=900");
        if (printWin) {
          printWin.document.open();
          printWin.document.write(printHtml);
          printWin.document.close();
          setTimeout(() => {
            printWin.focus();
            printWin.print();
          }, 300);
        } else {
          App.showToast("Please allow popups to print email.");
        }
      }
    }, 250);
  },

  simulateReply(type) {
    if (!this.selectedMessageDetail) return;
    App.showToast(`${type} draft created for: "${this.selectedMessageDetail.subject}"`);
  },

  toggleCurrentReadState() {
    if (this.selectedMsgIndex !== null) {
      this.toggleRead(this.selectedMsgIndex);
    }
  },

  toggleCurrentFlagState() {
    if (this.selectedMsgIndex !== null) {
      this.toggleFlag(this.selectedMsgIndex);
    }
  },

  toggleReadingPaneDarkMode() {
    const frame = document.getElementById("email-body-frame");
    if (frame && frame.contentDocument) {
      const doc = frame.contentDocument;
      const curBg = doc.body.style.backgroundColor;
      if (curBg === "rgb(37, 36, 35)" || curBg === "#252423") {
        doc.body.style.backgroundColor = "#ffffff";
        doc.body.style.color = "#201f1e";
      } else {
        doc.body.style.backgroundColor = "#252423";
        doc.body.style.color = "#f3f2f1";
      }
    }
  },

  async toggleRead(idx) {
    const msg = this.messages[idx];
    if (!msg) return;

    const newState = !msg.is_read;
    msg.is_read = newState;

    const dom = document.querySelector(`.mail-item[data-idx="${idx}"]`);
    if (dom) {
      if (newState) dom.classList.remove("unread");
      else dom.classList.add("unread");
    }

    try {
      await API.toggleRead(msg.folder_path, msg.msg_index, newState, msg.pst_path || this.currentPstPath);
    } catch (e) {
      console.error(e);
    }
  },

  async toggleFlag(idx) {
    const msg = this.messages[idx];
    if (!msg) return;

    const newState = !msg.is_flagged;
    msg.is_flagged = newState;

    this.renderMessageList();
    if (this.selectedMsgIndex !== null) {
      const found = document.querySelector(`.mail-item[data-idx="${this.selectedMsgIndex}"]`);
      if (found) {
        found.classList.add("selected");
        this.selectedMsgDom = found;
      }
    }
    try {
      await API.toggleFlag(msg.folder_path, msg.msg_index, newState, msg.pst_path || this.currentPstPath);
    } catch (e) {
      console.error(e);
    }
  },

  buildRecipientsHtml(detail) {
    if (!detail) return "";

    let toList = [];
    let ccList = [];
    let bccList = [];

    if (detail.recipients && detail.recipients.length > 0) {
      toList = detail.recipients.filter(r => r.type === "to");
      ccList = detail.recipients.filter(r => r.type === "cc");
      bccList = detail.recipients.filter(r => r.type === "bcc");
    } else if (detail.to_display) {
      const rawTos = detail.to_display.split(/;/).map(s => s.trim()).filter(Boolean);
      toList = rawTos.map(s => {
        const match = s.match(/(.*?)(?:<([^>]+)>)?$/);
        const name = match && match[1] ? match[1].trim() : s;
        const email = match && match[2] ? match[2].trim() : (s.includes("@") ? s : "");
        return { name: name || email, email: email, type: "to" };
      });
      if (detail.cc_display) {
        const rawCcs = detail.cc_display.split(/;/).map(s => s.trim()).filter(Boolean);
        ccList = rawCcs.map(s => {
          const match = s.match(/(.*?)(?:<([^>]+)>)?$/);
          const name = match && match[1] ? match[1].trim() : s;
          const email = match && match[2] ? match[2].trim() : (s.includes("@") ? s : "");
          return { name: name || email, email: email, type: "cc" };
        });
      }
    }

    const totalCount = toList.length + ccList.length + bccList.length;
    if (totalCount === 0) return "";

    const renderChip = (r) => {
      const hasEmail = r.email && r.email.trim();
      const hasName = r.name && r.name.trim();
      const isSame = hasName && hasEmail && r.name.toLowerCase() === r.email.toLowerCase();
      const tooltip = this.escapeHtml(r.email ? (r.name && !isSame ? `${r.name} <${r.email}>` : r.email) : r.name);

      return `
        <span class="recipient-chip" title="${tooltip}">
          ${hasName && !isSame ? `<span style="font-weight: 500;">${this.escapeHtml(r.name)}</span>` : ''}
          ${hasEmail ? `<span style="color: var(--accent-blue); ${hasName && !isSame ? 'margin-left: 4px; font-size: 11px;' : 'font-size: 12px;'}">&lt;${this.escapeHtml(r.email)}&gt;</span>` : (!hasName ? '' : '')}
        </span>
      `;
    };

    // If small number of recipients (<= 4 total), show them all inline cleanly
    const isLargeList = totalCount > 4 || toList.length > 3 || ccList.length > 2;

    if (!isLargeList) {
      let html = `<div class="reading-recipients-row">`;
      if (toList.length > 0) {
        html += `<span class="recipients-label">To:</span>` + toList.map(renderChip).join(" ");
      }
      if (ccList.length > 0) {
        html += `<span class="recipients-label" style="margin-left: 8px;">Cc:</span>` + ccList.map(renderChip).join(" ");
      }
      if (bccList.length > 0) {
        html += `<span class="recipients-label" style="margin-left: 8px;">Bcc:</span>` + bccList.map(renderChip).join(" ");
      }
      html += `</div>`;
      return html;
    }

    // Collapsed summary view (show first 3 To and first 2 Cc)
    const collapsedTo = toList.slice(0, 3);
    const collapsedCc = ccList.slice(0, 2);
    const hiddenCount = totalCount - (collapsedTo.length + collapsedCc.length);

    let summaryHtml = `<div class="reading-recipients-row" id="recipients-collapsed-view">`;
    if (collapsedTo.length > 0) {
      summaryHtml += `<span class="recipients-label">To:</span>` + collapsedTo.map(renderChip).join(" ");
    }
    if (collapsedCc.length > 0) {
      summaryHtml += `<span class="recipients-label" style="margin-left: 8px;">Cc:</span>` + collapsedCc.map(renderChip).join(" ");
    }
    if (hiddenCount > 0) {
      summaryHtml += `
        <button class="recipient-toggle-btn" onclick="MailView.toggleRecipientsDrawer(true)" title="Click to view all ${totalCount} recipients">
          +${hiddenCount} more ▾
        </button>
      `;
    }
    summaryHtml += `</div>`;

    // Expanded drawer view
    let expandedHtml = `
      <div class="recipients-full-drawer" id="recipients-expanded-view" style="display: none;">
        <div class="recipients-drawer-header" style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 4px; font-size: 12px; font-weight: 600; color: var(--reading-meta-label);">
          <span>All Recipients (${totalCount})</span>
          <button class="recipient-toggle-btn" onclick="MailView.toggleRecipientsDrawer(false)">
            Show less ▴
          </button>
        </div>
    `;

    if (toList.length > 0) {
      expandedHtml += `
        <div class="recipients-drawer-row">
          <span class="recipients-label" style="min-width: 48px;">To (${toList.length}):</span>
          <div class="recipients-drawer-chips">${toList.map(renderChip).join(" ")}</div>
        </div>
      `;
    }

    if (ccList.length > 0) {
      expandedHtml += `
        <div class="recipients-drawer-row">
          <span class="recipients-label" style="min-width: 48px;">Cc (${ccList.length}):</span>
          <div class="recipients-drawer-chips">${ccList.map(renderChip).join(" ")}</div>
        </div>
      `;
    }

    if (bccList.length > 0) {
      expandedHtml += `
        <div class="recipients-drawer-row">
          <span class="recipients-label" style="min-width: 48px;">Bcc (${bccList.length}):</span>
          <div class="recipients-drawer-chips">${bccList.map(renderChip).join(" ")}</div>
        </div>
      `;
    }

    expandedHtml += `</div>`;

    return summaryHtml + expandedHtml;
  },

  toggleRecipientsDrawer(expand) {
    const collapsed = document.getElementById("recipients-collapsed-view");
    const expanded = document.getElementById("recipients-expanded-view");
    if (!collapsed || !expanded) return;

    if (expand) {
      collapsed.style.display = "none";
      expanded.style.display = "flex";
    } else {
      collapsed.style.display = "flex";
      expanded.style.display = "none";
    }
  },

  // Helper methods
  getInitials(name) {
    if (!name) return "OL";
    const parts = name.replace(/[^\w\s]/g, "").trim().split(/\s+/);
    if (parts.length === 1) return parts[0].substring(0, 2).toUpperCase();
    return (parts[0][0] + parts[parts.length - 1][0]).toUpperCase();
  },

  getAvatarColor(name) {
    const colors = [
      "#0078d4", "#107c41", "#5c2d91", "#d83b01", "#008272",
      "#e3008c", "#004e8c", "#881798", "#498205", "#c239b3"
    ];
    let hash = 0;
    for (let i = 0; i < name.length; i++) {
      hash = name.charCodeAt(i) + ((hash << 5) - hash);
    }
    const idx = Math.abs(hash) % colors.length;
    return colors[idx];
  },

  formatSmartDate(timestamp, dateStr) {
    if (!timestamp && !dateStr) return "";
    let dt = timestamp ? new Date(timestamp * 1000) : new Date(dateStr);
    if (isNaN(dt.getTime())) return dateStr || "";

    const now = new Date();
    const isToday = dt.toDateString() === now.toDateString();

    if (isToday) {
      return dt.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    }

    const yesterday = new Date(now);
    yesterday.setDate(now.getDate() - 1);
    if (dt.toDateString() === yesterday.toDateString()) {
      return "Yesterday";
    }

    const isThisYear = dt.getFullYear() === now.getFullYear();
    if (isThisYear) {
      return dt.toLocaleDateString([], { month: 'short', day: 'numeric' });
    }

    return dt.toLocaleDateString([], { day: '2-digit', month: '2-digit', year: 'numeric' });
  },

  formatFullDateTime(timestamp, dateStr) {
    if (!timestamp && !dateStr) return "";
    let dt = timestamp ? new Date(timestamp * 1000) : new Date(dateStr);
    if (isNaN(dt.getTime())) return dateStr || "";

    return dt.toLocaleString([], {
      weekday: 'long',
      year: 'numeric',
      month: 'long',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit'
    });
  },

  getFileIconSvg(ext, isImage, isPdf) {
    const lExt = (ext || "").toLowerCase();
    if (isImage) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#0078d4"><rect x="3" y="3" width="18" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="2"></rect><circle cx="8.5" cy="8.5" r="1.5" fill="currentColor"></circle><polyline points="21 15 16 10 5 21" stroke="currentColor" stroke-width="2" fill="none"></polyline></svg>`;
    }
    if (isPdf) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#d13438"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><polyline points="14 2 14 8 20 8" stroke="currentColor" stroke-width="2" fill="none"></polyline><text x="8" y="18" font-size="7" font-weight="bold" fill="currentColor">PDF</text></svg>`;
    }
    if (["doc", "docx"].includes(lExt)) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#106ebe"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><text x="7" y="17" font-size="7" font-weight="bold" fill="currentColor">DOC</text></svg>`;
    }
    if (["xls", "xlsx", "csv"].includes(lExt)) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#107c41"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><text x="7" y="17" font-size="7" font-weight="bold" fill="currentColor">XLS</text></svg>`;
    }
    if (["ppt", "pptx"].includes(lExt)) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#d83b01"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><text x="7" y="17" font-size="7" font-weight="bold" fill="currentColor">PPT</text></svg>`;
    }
    if (["zip", "rar", "7z", "tar", "gz"].includes(lExt)) {
      return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#ffaa44"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><text x="7" y="17" font-size="7" font-weight="bold" fill="currentColor">ZIP</text></svg>`;
    }
    return `<svg width="24" height="24" viewBox="0 0 24 24" fill="#605e5c"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" stroke="currentColor" stroke-width="2" fill="none"></path><polyline points="14 2 14 8 20 8" stroke="currentColor" stroke-width="2" fill="none"></polyline></svg>`;
  },

  escapeHtml(str) {
    if (!str) return "";
    return str
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#039;");
  }
};
