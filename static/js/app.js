/**
 * app.js - Main Application State & View Routing Controller
 */

const App = {
  currentView: "mail", // "mail", "calendar", "contacts", "files"
  foldersTree: [],
  activePST: null,
  activeFilename: null,
  statusPollTimer: null,
  theme: "light",

  async init() {
    this.initTheme();
    this.bindGlobalEvents();
    MailView.init();

    await this.checkStatusAndLoad();
    this.startStatusPolling();
  },

  initTheme() {
    const savedTheme = localStorage.getItem("outlook_theme") || "light";
    this.setTheme(savedTheme);
  },

  setTheme(theme) {
    this.theme = theme;
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("outlook_theme", theme);

    const themeBtn = document.getElementById("btn-theme-toggle");
    if (themeBtn) {
      themeBtn.innerHTML = theme === "dark" 
        ? `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="5"></circle><line x1="12" y1="1" x2="12" y2="3"></line><line x1="12" y1="21" x2="12" y2="23"></line><line x1="4.22" y1="4.22" x2="5.64" y2="5.64"></line><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"></line><line x1="1" y1="12" x2="3" y2="12"></line><line x1="21" y1="12" x2="23" y2="12"></line><line x1="4.22" y1="19.78" x2="5.64" y2="18.36"></line><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"></line></svg>`
        : `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"></path></svg>`;
    }
  },

  bindGlobalEvents() {
    // Theme toggle
    document.getElementById("btn-theme-toggle")?.addEventListener("click", () => {
      this.setTheme(this.theme === "dark" ? "light" : "dark");
    });

    // Rail Navigation Items (Mail, Calendar, Contacts, Files)
    document.querySelectorAll(".rail-item").forEach(item => {
      item.addEventListener("click", () => {
        const view = item.dataset.view;
        if (view) this.switchView(view);
      });
    });

    // PST Badge button (opens switcher modal)
    document.getElementById("btn-pst-selector")?.addEventListener("click", () => {
      this.openPSTModal();
    });

    // Global Search Input
    const searchInput = document.getElementById("global-search-input");
    if (searchInput) {
      let debounce = null;
      searchInput.addEventListener("input", (e) => {
        clearTimeout(debounce);
        debounce = setTimeout(() => {
          const q = e.target.value.trim();
          if (q.length >= 2) {
            this.executeGlobalSearch(q);
          } else if (q.length === 0) {
            MailView.clearSearch();
          }
        }, 300);
      });

      searchInput.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          const q = searchInput.value.trim();
          if (q) this.executeGlobalSearch(q);
        } else if (e.key === "Escape") {
          searchInput.value = "";
          MailView.clearSearch();
        }
      });
    }

    // Modal Close buttons
    document.querySelectorAll(".modal-close-btn, .modal-backdrop").forEach(el => {
      el.addEventListener("click", (e) => {
        if (e.target === el) {
          document.querySelectorAll(".modal-backdrop").forEach(m => m.style.display = "none");
        }
      });
    });

    // Upload PST input
    const uploadInput = document.getElementById("pst-upload-input");
    if (uploadInput) {
      uploadInput.addEventListener("change", (e) => {
        const file = e.target.files[0];
        if (file) this.handlePSTUpload(file);
      });
    }

    // Keyboard Shortcuts
    window.addEventListener("keydown", (e) => {
      // Intercept Ctrl+P or Cmd+P to print the current email cleanly
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        MailView.printMessage();
        return;
      }

      if (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA") return;

      if (e.key === "/") {
        e.preventDefault();
        document.getElementById("global-search-input")?.focus();
      } else if (e.key === "j" || e.key === "ArrowDown") {
        e.preventDefault();
        this.navigateMessage(1);
      } else if (e.key === "k" || e.key === "ArrowUp") {
        e.preventDefault();
        this.navigateMessage(-1);
      } else if (e.key === "Escape") {
        document.querySelectorAll(".modal-backdrop").forEach(m => m.style.display = "none");
      }
    });
  },

  navigateMessage(delta) {
    if (!MailView.messages || MailView.messages.length === 0) return;
    let nextIdx = (MailView.selectedMsgIndex === null) ? 0 : MailView.selectedMsgIndex + delta;
    if (nextIdx < 0) nextIdx = 0;
    if (nextIdx >= MailView.messages.length) nextIdx = MailView.messages.length - 1;

    MailView.selectMessage(MailView.messages[nextIdx], nextIdx);
    const itemDom = document.querySelector(`.mail-item[data-idx="${nextIdx}"]`);
    itemDom?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  },

  switchView(viewName) {
    this.currentView = viewName;

    // Update rail active state
    document.querySelectorAll(".rail-item").forEach(item => {
      if (item.dataset.view === viewName) item.classList.add("active");
      else item.classList.remove("active");
    });

    // Hide all view panes
    document.getElementById("mail-main-view").style.display = "none";
    document.getElementById("calendar-main-view").style.display = "none";
    document.getElementById("contacts-main-view").style.display = "none";
    document.getElementById("files-main-view").style.display = "none";

    // Show active view
    if (viewName === "mail") {
      document.getElementById("mail-main-view").style.display = "flex";
    } else if (viewName === "calendar") {
      document.getElementById("calendar-main-view").style.display = "flex";
      CalendarView.init();
    } else if (viewName === "contacts") {
      document.getElementById("contacts-main-view").style.display = "flex";
      ContactsView.init();
    } else if (viewName === "files") {
      document.getElementById("files-main-view").style.display = "flex";
      FilesView.init();
    }
  },

  async checkStatusAndLoad() {
    try {
      const statusData = await API.getStatus();
      if (statusData.has_pst) {
        this.activePST = statusData.active_pst;
        this.activeFilename = statusData.active_filename;
        this.updatePSTBadge(statusData.active_filename, statusData.stats?.file_size);
        await this.loadFolderTree();
      } else {
        this.openPSTModal();
      }
    } catch (e) {
      console.error("Error checking status:", e);
    }
  },

  startStatusPolling() {
    if (this.statusPollTimer) clearInterval(this.statusPollTimer);
    this.statusPollTimer = setInterval(async () => {
      try {
        const data = await API.getStatus();
        if (data.has_pst && data.stats) {
          const prog = data.stats.progress;
          const statusIndicator = document.getElementById("nav-index-status");
          const storageBar = document.getElementById("storage-fill-bar");
          const footerStats = document.getElementById("sidebar-footer-stats");

          if (footerStats) {
            const formattedSize = this.formatBytes(data.stats.file_size);
            footerStats.textContent = `${formattedSize} • ${data.stats.indexed_messages.toLocaleString()} msgs`;
          }

          if (prog && prog.is_indexing) {
            if (statusIndicator) {
              statusIndicator.innerHTML = `
                <div class="spinner" style="width: 14px; height: 14px; border: 2px solid rgba(255,255,255,0.3); border-top-color: #fff; border-radius: 50%; animation: spin 0.8s linear infinite;"></div>
                <span>Indexing (${prog.percent}%)...</span>
              `;
              statusIndicator.style.display = "flex";
            }
            if (storageBar) storageBar.style.width = `${prog.percent}%`;
          } else {
            if (statusIndicator) {
              statusIndicator.innerHTML = `
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                  <path d="M20 6L9 17l-5-5"></path>
                </svg>
                <span>Indexed</span>
              `;
              statusIndicator.style.display = "flex";
            }
            if (storageBar) storageBar.style.width = "100%";
          }
        }
      } catch (e) {}
    }, 2000);
  },

  updatePSTBadge(filename, sizeBytes) {
    const badge = document.getElementById("btn-pst-selector");
    if (badge) {
      const sizeStr = sizeBytes ? ` (${this.formatBytes(sizeBytes)})` : "";
      badge.innerHTML = `
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path>
          <polyline points="14 2 14 8 20 8"></polyline>
        </svg>
        <span>${filename || 'Select PST'}${sizeStr}</span>
      `;
    }
  },

  async loadFolderTree() {
    try {
      const data = await API.getFolders();
      this.foldersTree = data.tree || [];
      this.renderFolderTree();

      // Automatically select default folder (Sent Items, Inbox, or Archive)
      const defaultFolder = this.findBestDefaultFolder(this.foldersTree);
      if (defaultFolder) {
        await MailView.selectFolder(defaultFolder.path, defaultFolder.name);
      }
    } catch (e) {
      console.error("Error loading folder tree:", e);
    }
  },

  findBestDefaultFolder(nodes) {
    let candidate = null;
    const search = (list) => {
      for (const n of list) {
        const ln = n.name.toLowerCase();
        if (ln.includes("inbox") && n.message_count > 0) return n;
        if (ln.includes("sent") && n.message_count > 0 && !candidate) candidate = n;
        if (ln.includes("archive") && n.message_count > 0 && !candidate) candidate = n;
        if (n.message_count > 0 && !candidate) candidate = n;
        if (n.children && n.children.length > 0) {
          const res = search(n.children);
          if (res && res.name.toLowerCase().includes("inbox")) return res;
          if (res && !candidate) candidate = res;
        }
      }
      return null;
    };
    const foundInbox = search(nodes);
    return foundInbox || candidate || (nodes[0] ? (nodes[0].children?.[0] || nodes[0]) : null);
  },

  renderFolderTree() {
    const container = document.getElementById("folder-tree-list");
    if (!container) return;

    container.innerHTML = "";

    // Favorites Quick Links
    const favorites = [];
    const collectFavs = (nodes) => {
      for (const n of nodes) {
        const ln = n.name.toLowerCase();
        if (["inbox", "sent items", "archive", "deleted items", "drafts"].includes(ln)) {
          favorites.push(n);
        }
        if (n.children) collectFavs(n.children);
      }
    };
    collectFavs(this.foldersTree);

    if (favorites.length > 0) {
      const favHeader = document.createElement("div");
      favHeader.className = "folder-section-title";
      favHeader.textContent = "Favorites";
      container.appendChild(favHeader);

      favorites.forEach(f => {
        const itemEl = this.createFolderItemElement(f, false, 0);
        container.appendChild(itemEl);
      });
    }

    // Folders Tree Hierarchy
    const allHeader = document.createElement("div");
    allHeader.className = "folder-section-title";
    allHeader.style.marginTop = "12px";
    allHeader.textContent = "Folders";
    container.appendChild(allHeader);

    this.foldersTree.forEach(node => {
      this.renderFolderNode(node, container, 0);
    });
  },

  renderFolderNode(node, container, depth = 0) {
    const hasChildren = node.children && node.children.length > 0;
    const itemEl = this.createFolderItemElement(node, hasChildren, depth);
    container.appendChild(itemEl);

    if (hasChildren) {
      const subContainer = document.createElement("div");
      subContainer.className = "folder-sub-tree";
      // Auto expand top levels
      const isExpanded = depth < 1 || node.name.includes("Top of Outlook");
      subContainer.style.display = isExpanded ? "block" : "none";

      node.children.forEach(child => {
        this.renderFolderNode(child, subContainer, depth + 1);
      });
      container.appendChild(subContainer);

      const chevron = itemEl.querySelector(".folder-chevron");
      if (chevron) {
        if (isExpanded) chevron.classList.add("expanded");
        chevron.addEventListener("click", (e) => {
          e.stopPropagation();
          const visible = subContainer.style.display !== "none";
          subContainer.style.display = visible ? "none" : "block";
          if (visible) chevron.classList.remove("expanded");
          else chevron.classList.add("expanded");
        });
      }
    }
  },

  createFolderItemElement(folder, hasChildren, depth) {
    const item = document.createElement("div");
    item.className = "folder-item";
    item.style.paddingLeft = `${10 + (depth * 14)}px`;
    item.dataset.path = folder.path;

    const iconSvg = this.getFolderIconSvg(folder.type, folder.name);

    item.innerHTML = `
      ${hasChildren ? `
        <span class="folder-chevron">
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
            <polyline points="9 18 15 12 9 6"></polyline>
          </svg>
        </span>
      ` : `<span style="width: 18px; height: 18px; margin-right: 2px;"></span>`}
      <span class="folder-icon">${iconSvg}</span>
      <span class="folder-name" title="${this.escapeHtml(folder.name)}">${this.escapeHtml(folder.name)}</span>
      ${folder.message_count > 0 ? `
        <span class="folder-count-badge">${folder.message_count.toLocaleString()}</span>
      ` : ''}
    `;

    item.addEventListener("click", () => {
      document.querySelectorAll(".folder-item").forEach(f => f.classList.remove("active"));
      item.classList.add("active");
      this.switchView("mail");
      MailView.selectFolder(folder.path, folder.name);
    });

    return item;
  },

  async executeGlobalSearch(query) {
    this.switchView("mail");
    if (!query || !query.trim()) {
      MailView.clearSearch();
    } else {
      await MailView.searchGlobal(query.trim());
    }
  },

  async openPSTModal() {
    const modal = document.getElementById("pst-selector-modal");
    const listContainer = document.getElementById("pst-files-list");
    if (!modal || !listContainer) return;

    listContainer.innerHTML = `<div style="text-align: center; padding: 20px;">Scanning for PST files...</div>`;
    modal.style.display = "flex";

    try {
      const data = await API.getPSTs();
      if (!data.psts || data.psts.length === 0) {
        listContainer.innerHTML = `
          <div style="text-align: center; padding: 20px; color: var(--mail-snippet-text);">
            No .pst files found in directory. Please upload a .pst file below.
          </div>
        `;
        return;
      }

      listContainer.innerHTML = "";
      data.psts.forEach(pst => {
        const row = document.createElement("div");
        row.style.display = "flex";
        row.style.alignItems = "center";
        row.style.justifyContent = "space-between";
        row.style.padding = "12px 14px";
        row.style.border = "1px solid var(--border-color)";
        row.style.borderRadius = "6px";
        row.style.marginBottom = "8px";
        row.style.background = pst.is_active ? "var(--accent-blue-light)" : "var(--card-bg)";

        row.innerHTML = `
          <div>
            <div style="font-weight: 600; color: var(--reading-text); font-size: 14px;">${this.escapeHtml(pst.filename)}</div>
            <div style="font-size: 12px; color: var(--reading-meta-label); margin-top: 2px;">Size: ${this.escapeHtml(pst.formatted_size)} &bull; ${this.escapeHtml(pst.path)}</div>
          </div>
          <div class="pst-action-slot"></div>
        `;
        const slot = row.querySelector(".pst-action-slot");
        if (pst.is_active) {
          slot.innerHTML = `<span style="font-size: 12px; font-weight: 600; color: var(--accent-blue);">Active File</span>`;
        } else {
          const openBtn = document.createElement("button");
          openBtn.className = "btn-primary";
          openBtn.style.fontSize = "12px";
          openBtn.style.padding = "4px 12px";
          openBtn.textContent = "Open PST";
          openBtn.addEventListener("click", () => this.selectPSTFile(pst.path));
          slot.appendChild(openBtn);
        }
        listContainer.appendChild(row);
      });
    } catch (e) {
      listContainer.innerHTML = `<div style="color: #d13438; padding: 20px;">Error: ${this.escapeHtml(e.message)}</div>`;
    }
  },

  async selectPSTFile(pstPath) {
    try {
      this.showToast("Opening PST file...");
      await API.selectPST(pstPath);
      document.getElementById("pst-selector-modal").style.display = "none";
      MailView.resetState();
      await this.checkStatusAndLoad();
      this.showToast("PST opened successfully!");
    } catch (e) {
      alert("Failed to open PST: " + e.message);
    }
  },

  async handlePSTUpload(file) {
    const progressContainer = document.getElementById("upload-progress-box");
    const progressFill = document.getElementById("upload-progress-fill");
    const progressText = document.getElementById("upload-progress-text");

    if (progressContainer) progressContainer.style.display = "block";

    try {
      this.showToast(`Uploading ${file.name}...`);
      await API.uploadPST(file, (percent) => {
        if (progressFill) progressFill.style.width = `${percent}%`;
        if (progressText) progressText.textContent = `Uploading: ${Math.round(percent)}%`;
      });

      this.showToast("PST uploaded and initialized!");
      document.getElementById("pst-selector-modal").style.display = "none";
      MailView.resetState();
      await this.checkStatusAndLoad();
    } catch (e) {
      alert("Upload failed: " + e.message);
    } finally {
      if (progressContainer) progressContainer.style.display = "none";
    }
  },

  showToast(message) {
    const container = document.getElementById("toast-container");
    if (!container) return;

    const toast = document.createElement("div");
    toast.className = "toast";
    toast.innerHTML = `
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="color: var(--accent-blue);">
        <circle cx="12" cy="12" r="10"></circle>
        <line x1="12" y1="16" x2="12" y2="12"></line>
        <line x1="12" y1="8" x2="12.01" y2="8"></line>
      </svg>
      <span>${this.escapeHtml(message)}</span>
    `;

    container.appendChild(toast);
    setTimeout(() => {
      toast.style.opacity = "0";
      toast.style.transform = "translateX(100%)";
      toast.style.transition = "all 0.3s ease-out";
      setTimeout(() => toast.remove(), 300);
    }, 3500);
  },

  getFolderIconSvg(type, name) {
    const lt = (type || "").toLowerCase();
    const ln = (name || "").toLowerCase();

    if (lt === "inbox" || ln.includes("inbox")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="22 12 16 12 14 15 10 15 8 12 2 12"></polyline><path d="M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"></path></svg>`;
    }
    if (lt === "sent" || ln.includes("sent")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="22" y1="2" x2="11" y2="13"></line><polygon points="22 2 15 22 11 13 2 9 22 2"></polygon></svg>`;
    }
    if (lt === "drafts" || ln.includes("draft")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 20h9"></path><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"></path></svg>`;
    }
    if (lt === "deleted" || ln.includes("delete") || ln.includes("trash")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>`;
    }
    if (lt === "archive" || ln.includes("archive")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="21 8 21 21 3 21 3 8"></polyline><rect x="1" y="3" width="22" height="5"></rect><line x1="10" y1="12" x2="14" y2="12"></line></svg>`;
    }
    if (lt === "calendar" || ln.includes("calendar")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="4" width="18" height="18" rx="2" ry="2"></rect><line x1="16" y1="2" x2="16" y2="6"></line><line x1="8" y1="2" x2="8" y2="6"></line><line x1="3" y1="10" x2="21" y2="10"></line></svg>`;
    }
    if (lt === "contacts" || ln.includes("contact")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"></path><circle cx="9" cy="7" r="4"></circle></svg>`;
    }
    if (lt === "sync" || ln.includes("sync")) {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"></polyline><polyline points="1 20 1 14 7 14"></polyline><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path></svg>`;
    }
    return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path></svg>`;
  },

  formatBytes(bytes) {
    if (!bytes) return "0 B";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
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

window.addEventListener("DOMContentLoaded", () => App.init());
