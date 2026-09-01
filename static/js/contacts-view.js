/**
 * contacts-view.js - People / Contacts Module Controller
 */

const ContactsView = {
  contacts: [],
  currentPage: 1,
  pageSize: 50,
  totalPages: 1,
  searchQuery: "",

  async init() {
    this.bindEvents();
    await this.loadContacts();
  },

  bindEvents() {
    const searchInput = document.getElementById("contacts-search-input");
    if (searchInput) {
      let debounceTimer = null;
      searchInput.addEventListener("input", (e) => {
        clearTimeout(debounceTimer);
        debounceTimer = setTimeout(() => {
          this.searchQuery = e.target.value;
          this.currentPage = 1;
          this.loadContacts();
        }, 300);
      });
    }
  },

  async loadContacts() {
    const container = document.getElementById("contacts-grid-container");
    if (!container) return;

    container.innerHTML = `
      <div class="state-container">
        <div class="spinner" style="width: 28px; height: 28px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 12px;"></div>
        <div class="state-title">Loading contacts...</div>
      </div>
    `;

    try {
      const data = await API.getContacts(this.currentPage, this.pageSize, this.searchQuery);
      this.contacts = data.contacts || [];
      this.totalPages = data.total_pages || 1;

      const titleCount = document.getElementById("contacts-total-count");
      if (titleCount) {
        titleCount.textContent = `${data.total.toLocaleString()} total contacts`;
      }

      this.renderContacts();
    } catch (err) {
      console.error("Error loading contacts:", err);
      container.innerHTML = `
        <div class="state-container">
          <div class="state-title" style="color: #d13438;">Error loading contacts</div>
          <div class="state-subtitle">${err.message}</div>
        </div>
      `;
    }
  },

  renderContacts() {
    const container = document.getElementById("contacts-grid-container");
    if (!container) return;

    if (!this.contacts || this.contacts.length === 0) {
      container.innerHTML = `
        <div class="state-container">
          <svg class="state-icon" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"></path>
            <circle cx="9" cy="7" r="4"></circle>
            <path d="M23 21v-2a4 4 0 0 0-3-3.87"></path>
            <path d="M16 3.13a4 4 0 0 1 0 7.75"></path>
          </svg>
          <div class="state-title">No contacts found</div>
          <div class="state-subtitle">No contacts match your query.</div>
        </div>
      `;
      return;
    }

    container.innerHTML = "";

    this.contacts.forEach((contact, idx) => {
      const avatarColor = MailView.getAvatarColor(contact.name || contact.email || "User");
      const initials = MailView.getInitials(contact.name || contact.email || "CO");

      const card = document.createElement("div");
      card.className = "contact-card";

      card.innerHTML = `
        <div class="reading-sender-avatar" style="background-color: ${avatarColor};">
          ${initials}
        </div>
        <div style="flex: 1; min-width: 0;">
          <div style="font-size: 14px; font-weight: 600; color: var(--reading-text); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;">
            ${this.escapeHtml(contact.name || 'Unknown Contact')}
          </div>
          ${contact.email ? `
            <div style="font-size: 12px; color: var(--accent-blue); margin-top: 2px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;">
              ${this.escapeHtml(contact.email)}
            </div>
          ` : ''}
          ${contact.snippet ? `
            <div style="font-size: 11px; color: var(--reading-meta-label); margin-top: 4px; line-height: 1.3;">
              ${this.escapeHtml(contact.snippet)}
            </div>
          ` : ''}
          <div style="margin-top: 8px;">
            <button class="btn-secondary" style="font-size: 11px; padding: 2px 8px;" onclick="ContactsView.viewContactCard('${contact.folder_path}', ${contact.msg_index})">
              View Contact
            </button>
          </div>
        </div>
      `;

      container.appendChild(card);
    });
  },

  async viewContactCard(folderPath, msgIndex) {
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
