/**
 * contacts-view.js - People / Contacts Module Controller
 */

const ContactsView = {
  contacts: [],
  currentPage: 1,
  pageSize: 50,
  totalPages: 1,
  searchQuery: "",
  eventsBound: false,

  async init() {
    this.bindEvents();
    await this.loadContacts();
  },

  bindEvents() {
    if (this.eventsBound) return;
    this.eventsBound = true;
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
      const scrollParent = container.closest(".view-content-body");
      if (scrollParent) scrollParent.scrollTop = 0;
    } catch (err) {
      console.error("Error loading contacts:", err);
      container.innerHTML = `
        <div class="state-container">
          <div class="state-title" style="color: #d13438;">Error loading contacts</div>
          <div class="state-subtitle">${this.escapeHtml(err.message)}</div>
        </div>
      `;
    }
  },

  renderContacts() {
    const container = document.getElementById("contacts-grid-container");
    if (!container) return;

    const oldPag = document.getElementById("contacts-pagination");
    if (oldPag) oldPag.remove();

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

    this.contacts.forEach((contact) => {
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
            <button class="btn-secondary view-contact-btn" style="font-size: 11px; padding: 2px 8px;">
              View Contact
            </button>
          </div>
        </div>
      `;

      card.querySelector(".view-contact-btn")?.addEventListener("click", () => {
        this.viewContactCard(contact.folder_path, contact.msg_index, contact.pst_path || null);
      });
      container.appendChild(card);
    });

    if (this.totalPages > 1 && container.parentElement) {
      const pagEl = document.createElement("div");
      pagEl.id = "contacts-pagination";
      pagEl.style.display = "flex";
      pagEl.style.alignItems = "center";
      pagEl.style.justifyContent = "space-between";
      pagEl.style.padding = "16px 0";
      pagEl.style.marginTop = "12px";

      pagEl.innerHTML = `
        <button class="btn-secondary" ${this.currentPage <= 1 ? 'disabled' : ''}>&larr; Previous</button>
        <span style="font-size: 13px;">Page ${this.currentPage} of ${this.totalPages}</span>
        <button class="btn-secondary" ${this.currentPage >= this.totalPages ? 'disabled' : ''}>Next &rarr;</button>
      `;

      const [prevBtn, , nextBtn] = pagEl.children;
      prevBtn.onclick = () => {
        if (this.currentPage > 1) {
          this.currentPage--;
          this.loadContacts();
        }
      };
      nextBtn.onclick = () => {
        if (this.currentPage < this.totalPages) {
          this.currentPage++;
          this.loadContacts();
        }
      };

      container.parentElement.appendChild(pagEl);
    }
  },

  async viewContactCard(folderPath, msgIndex, pstPath = null) {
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
