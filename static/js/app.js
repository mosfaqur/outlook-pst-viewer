/**
 * app.js - Main Application State & View Routing Controller
 */

const App = {
  currentView: "mail", // "mail", "calendar", "contacts", "files"
  foldersTree: [],
  activePST: null,
  activeFilename: null,
  enabledPSTs: [],
  enabledCount: 0,
  cachedPSTList: [],
  statusPollTimer: null,
  theme: "light",
  officePreviewMode: "pdf",
  nativeGui: false,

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
        const files = Array.from(e.target.files || []);
        if (files.length > 0) this.handlePSTUploads(files);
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
      if (statusData.office_preview_mode) {
        this.officePreviewMode = statusData.office_preview_mode;
      }
      this.nativeGui = Boolean(statusData.native_gui);
      this.enabledPSTs = statusData.enabled_psts || [];
      this.enabledCount = statusData.enabled_count ?? this.enabledPSTs.length;
      const nativeBrowseRow = document.getElementById("native-browse-pst-row");
      if (nativeBrowseRow) {
        nativeBrowseRow.style.display = this.nativeGui ? "block" : "none";
      }
      if (statusData.has_pst) {
        this.activePST = statusData.active_pst;
        this.activeFilename = statusData.active_filename;
        this.updatePSTBadge(statusData.active_filename, statusData.stats?.file_size, this.enabledCount);
        await this.loadFolderTree();
      } else {
        this.activePST = null;
        this.activeFilename = null;
        this.updatePSTBadge("No PST Active (Click to Select)", 0, 0);
        this.foldersTree = [];
        this.renderFolderTree();
        MailView.resetState();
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

  updatePSTBadge(filename, sizeBytes, enabledCount = 1) {
    const badge = document.getElementById("btn-pst-selector");
    if (badge) {
      const sizeStr = sizeBytes ? ` (${this.formatBytes(sizeBytes)})` : "";
      const label = enabledCount === 0
        ? "No PST Enabled"
        : (filename || "Select PST") + sizeStr;
      badge.innerHTML = `
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path>
          <polyline points="14 2 14 8 20 8"></polyline>
        </svg>
        <span>${this.escapeHtml(label)}</span>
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
        await MailView.selectFolder(defaultFolder.path, defaultFolder.name, true, defaultFolder.pst_path || null);
      } else {
        const titleEl = document.getElementById("current-folder-title");
        if (titleEl) titleEl.textContent = this.enabledCount === 0 ? "No PST Enabled" : "No Folders";
        const countEl = document.getElementById("current-folder-count");
        if (countEl) countEl.textContent = "0 messages";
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
        const srcTag = (this.enabledCount > 1 && f.pst_path)
          ? f.pst_path.split(/[\\/]/).pop().replace(/\.(pst|ost)$/i, "")
          : null;
        const itemEl = this.createFolderItemElement(f, false, 0, srcTag);
        container.appendChild(itemEl);
      });
    }

    if (this.foldersTree.length === 0) {
      container.innerHTML = `
        <div style="padding: 18px 12px; text-align: center; color: var(--reading-meta-label); font-size: 12px;">
          <div style="margin-bottom: 10px;">No PST/OST archive enabled.</div>
          <button class="btn-primary" style="font-size: 12px; padding: 6px 12px;" onclick="App.openPSTModal()">Select PST Files</button>
        </div>
      `;
      return;
    }

    // Folders Tree Hierarchy
    const allHeader = document.createElement("div");
    allHeader.className = "folder-section-title";
    allHeader.style.marginTop = "12px";
    allHeader.textContent = this.enabledCount > 1 ? "Mailboxes" : "Folders";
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
      const isExpanded = depth < 1 || node.type === "mailbox" || node.name.includes("Top of Outlook");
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

  createFolderItemElement(folder, hasChildren, depth, sourceLabel = null) {
    const item = document.createElement("div");
    item.className = "folder-item";
    item.style.paddingLeft = `${10 + (depth * 14)}px`;
    item.dataset.path = folder.path;
    if (folder.pst_path) {
      item.dataset.pstPath = folder.pst_path;
    }

    const iconSvg = this.getFolderIconSvg(folder.type, folder.name);
    const displayLabel = sourceLabel ? `${folder.name} (${sourceLabel})` : folder.name;

    item.innerHTML = `
      ${hasChildren ? `
        <span class="folder-chevron">
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
            <polyline points="9 18 15 12 9 6"></polyline>
          </svg>
        </span>
      ` : `<span style="width: 18px; height: 18px; margin-right: 2px;"></span>`}
      <span class="folder-icon">${iconSvg}</span>
      <span class="folder-name" title="${this.escapeHtml(displayLabel)}">${this.escapeHtml(displayLabel)}</span>
      ${folder.message_count > 0 ? `
        <span class="folder-count-badge">${folder.message_count.toLocaleString()}</span>
      ` : ''}
    `;

    item.addEventListener("click", () => {
      document.querySelectorAll(".folder-item").forEach(f => f.classList.remove("active"));
      item.classList.add("active");
      this.switchView("mail");
      MailView.selectFolder(folder.path, displayLabel, true, folder.pst_path || null);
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
    await this.refreshPSTModalList();
  },

  async refreshPSTModalList() {
    const listContainer = document.getElementById("pst-files-list");
    const summaryEl = document.getElementById("pst-selection-summary");
    if (!listContainer) return;

    try {
      const data = await API.getPSTs();
      this.cachedPSTList = data.psts || [];
      const enabledCount = data.enabled_count ?? this.cachedPSTList.filter(p => p.enabled).length;
      if (summaryEl) {
        summaryEl.textContent = `${enabledCount} of ${this.cachedPSTList.length} file${this.cachedPSTList.length === 1 ? '' : 's'} enabled`;
      }

      if (!data.psts || data.psts.length === 0) {
        listContainer.innerHTML = `
          <div style="text-align: center; padding: 20px; color: var(--mail-snippet-text);">
            No .pst or .ost files found yet. Use <strong>Browse &amp; Add</strong> above or upload a file below.
          </div>
        `;
        return;
      }

      listContainer.innerHTML = "";
      data.psts.forEach(pst => {
        const isEnabled = Boolean(pst.enabled ?? pst.is_active);
        const row = document.createElement("div");
        row.style.display = "flex";
        row.style.alignItems = "center";
        row.style.justifyContent = "space-between";
        row.style.gap = "12px";
        row.style.padding = "10px 14px";
        row.style.border = `1px solid ${pst.error ? '#d13438' : (isEnabled ? 'var(--accent-blue)' : 'var(--border-color)')}`;
        row.style.borderRadius = "6px";
        row.style.marginBottom = "8px";
        row.style.background = isEnabled ? "var(--accent-blue-light)" : "var(--card-bg)";
        row.style.opacity = isEnabled ? "1" : "0.82";

        const indexedInfo = pst.indexed_messages > 0
          ? ` &bull; ${pst.indexed_messages.toLocaleString()} indexed msgs`
          : "";

        row.innerHTML = `
          <div style="display: flex; align-items: center; gap: 12px; min-width: 0; flex: 1;">
            <label class="pst-switch" title="${isEnabled ? 'Disable this PST' : 'Enable this PST'}">
              <input type="checkbox" class="pst-toggle-input" ${isEnabled ? 'checked' : ''}>
              <span class="pst-slider"></span>
            </label>
            <div style="min-width: 0; flex: 1;">
              <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap;">
                <span style="font-weight: 600; color: var(--reading-text); font-size: 13.5px; word-break: break-all;">${this.escapeHtml(pst.filename)}</span>
                <span class="pst-status-pill ${isEnabled ? 'enabled' : 'disabled'}">${isEnabled ? 'Enabled' : 'Disabled'}</span>
              </div>
              <div style="font-size: 11.5px; color: var(--reading-meta-label); margin-top: 2px; word-break: break-all;">
                ${this.escapeHtml(pst.formatted_size)}${indexedInfo} &bull; ${this.escapeHtml(pst.path)}
              </div>
              ${pst.error ? `<div style="font-size: 11.5px; color: #d13438; margin-top: 4px; word-break: break-word;">${this.escapeHtml(pst.error)}</div>` : ''}
            </div>
          </div>
          <div class="pst-action-slot" style="display: flex; align-items: center; gap: 6px; flex-shrink: 0;"></div>
        `;

        const toggleInput = row.querySelector(".pst-toggle-input");
        toggleInput?.addEventListener("change", async (e) => {
          const targetChecked = e.target.checked;
          toggleInput.disabled = true;
          await this.togglePSTFile(pst.path, targetChecked, toggleInput);
          toggleInput.disabled = false;
        });

        const slot = row.querySelector(".pst-action-slot");
        const onlyBtn = document.createElement("button");
        onlyBtn.className = "btn-secondary";
        onlyBtn.style.fontSize = "11.5px";
        onlyBtn.style.padding = "4px 10px";
        onlyBtn.title = "Enable only this PST";
        onlyBtn.textContent = "Only";
        onlyBtn.addEventListener("click", () => this.selectPSTFile(pst.path));
        slot.appendChild(onlyBtn);

        const removeBtn = document.createElement("button");
        removeBtn.className = "btn-secondary";
        removeBtn.style.fontSize = "12px";
        removeBtn.style.padding = "4px 8px";
        removeBtn.title = "Remove from list";
        removeBtn.innerHTML = "&times;";
        removeBtn.addEventListener("click", () => this.removePSTFromList(pst.path));
        slot.appendChild(removeBtn);

        listContainer.appendChild(row);
      });
    } catch (e) {
      listContainer.innerHTML = `
        <div style="color: #d13438; padding: 20px; text-align: center;">
          <div style="margin-bottom: 10px;">Error: ${this.escapeHtml(e.message || "Failed to scan PST files")}</div>
          <button class="btn-secondary" style="font-size: 12px; padding: 5px 12px;" onclick="App.refreshPSTModalList()">Retry Scan</button>
        </div>
      `;
    }
  },

  async refreshActiveViewsAfterPSTChange() {
    MailView.resetState();
    await this.checkStatusAndLoadKeepingModal();
    if (this.currentView === "calendar") CalendarView.init();
    else if (this.currentView === "contacts") ContactsView.init();
    else if (this.currentView === "files") FilesView.init();
  },

  async checkStatusAndLoadKeepingModal() {
    try {
      const statusData = await API.getStatus();
      if (statusData.office_preview_mode) {
        this.officePreviewMode = statusData.office_preview_mode;
      }
      this.nativeGui = Boolean(statusData.native_gui);
      this.enabledPSTs = statusData.enabled_psts || [];
      this.enabledCount = statusData.enabled_count ?? this.enabledPSTs.length;
      if (statusData.has_pst) {
        this.activePST = statusData.active_pst;
        this.activeFilename = statusData.active_filename;
        this.updatePSTBadge(statusData.active_filename, statusData.stats?.file_size, this.enabledCount);
        await this.loadFolderTree();
      } else {
        this.activePST = null;
        this.activeFilename = null;
        this.updatePSTBadge("No PST Active (Click to Select)", 0, 0);
        this.foldersTree = [];
        this.renderFolderTree();
      }
    } catch (e) {
      console.error("Error refreshing PST views:", e);
    }
  },

  async togglePSTFile(pstPath, enabled, inputEl = null) {
    try {
      this.showToast(enabled ? "Enabling PST..." : "Disabling PST...");
      await API.togglePST(pstPath, enabled);
      await this.refreshPSTModalList();
      await this.refreshActiveViewsAfterPSTChange();
      this.showToast(enabled ? "PST enabled!" : "PST disabled");
    } catch (e) {
      if (inputEl) inputEl.checked = !enabled;
      const msg = (e && e.message) ? e.message : String(e);
      alert(msg.toLowerCase().startsWith("failed to open") ? msg : "Failed to toggle PST: " + msg);
      await this.refreshPSTModalList();
    }
  },

  async setAllPSTsEnabled(enableAll) {
    try {
      if (!enableAll) {
        await API.setPSTSelection([]);
        this.showToast("All PST files disabled");
      } else {
        const paths = (this.cachedPSTList || []).map(p => p.path);
        const res = await API.setPSTSelection(paths);
        if (res.errors && res.errors.length > 0) {
          alert("Some PST files could not be opened:\n\n" + res.errors.join("\n"));
        } else {
          this.showToast(`Enabled ${res.enabled_count} PST file(s)`);
        }
      }
      await this.refreshPSTModalList();
      await this.refreshActiveViewsAfterPSTChange();
    } catch (e) {
      alert("Failed to update selection: " + (e.message || e));
    }
  },

  async removePSTFromList(pstPath) {
    try {
      await API.removePST(pstPath);
      await this.refreshPSTModalList();
      await this.refreshActiveViewsAfterPSTChange();
      this.showToast("Removed from list");
    } catch (e) {
      alert("Failed to remove PST: " + (e.message || e));
    }
  },

  async browseNativePST() {
    try {
      const res = await API.browseLocalPST();
      if (res.cancelled) return;
      if (res.errors && res.errors.length > 0) {
        alert("Some selected files had errors:\n\n" + res.errors.join("\n"));
      }
      await this.refreshPSTModalList();
      await this.refreshActiveViewsAfterPSTChange();
      this.showToast(`Added ${(res.added || []).length || 1} PST file(s)!`);
    } catch (e) {
      const msg = (e && e.message) ? e.message : String(e);
      alert(msg.toLowerCase().startsWith("failed to open") ? msg : "Failed to open PST: " + msg);
      await this.refreshPSTModalList();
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
      const msg = (e && e.message) ? e.message : String(e);
      alert(msg.toLowerCase().startsWith("failed to open") ? msg : "Failed to open PST: " + msg);
    }
  },

  async handlePSTUploads(files) {
    for (const file of files) {
      await this.handlePSTUpload(file, true);
    }
    await this.refreshPSTModalList();
    await this.refreshActiveViewsAfterPSTChange();
  },

  async handlePSTUpload(file, keepModalOpen = false) {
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

      this.showToast("PST uploaded and enabled!");
      if (!keepModalOpen) {
        document.getElementById("pst-selector-modal").style.display = "none";
        MailView.resetState();
        await this.checkStatusAndLoad();
      }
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

    if (lt === "mailbox") {
      return `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><ellipse cx="12" cy="5" rx="9" ry="3"></ellipse><path d="M21 12c0 1.66-4 3-9 3s-9-1.34-9-3"></path><path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"></path></svg>`;
    }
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
