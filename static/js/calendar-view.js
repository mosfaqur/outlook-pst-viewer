/**
 * calendar-view.js - Calendar Module Controller
 */

const CalendarView = {
  events: [],
  currentPage: 1,
  pageSize: 50,
  totalPages: 1,
  searchQuery: "",
  eventsBound: false,

  async init() {
    this.bindEvents();
    await this.loadEvents();
  },

  bindEvents() {
    if (this.eventsBound) return;
    this.eventsBound = true;
    const searchInput = document.getElementById("calendar-search-input");
    if (searchInput) {
      let debounceTimer = null;
      searchInput.addEventListener("input", (e) => {
        clearTimeout(debounceTimer);
        debounceTimer = setTimeout(() => {
          this.searchQuery = e.target.value;
          this.currentPage = 1;
          this.loadEvents();
        }, 300);
      });
    }
  },

  async loadEvents() {
    const container = document.getElementById("calendar-agenda-container");
    if (!container) return;

    container.innerHTML = `
      <div class="state-container">
        <div class="spinner" style="width: 28px; height: 28px; border: 3px solid rgba(0,120,212,0.2); border-top-color: var(--accent-blue); border-radius: 50%; animation: spin 0.8s linear infinite; margin-bottom: 12px;"></div>
        <div class="state-title">Loading calendar events...</div>
      </div>
    `;

    try {
      const data = await API.getCalendarEvents(this.currentPage, this.pageSize, this.searchQuery);
      this.events = data.events || [];
      this.totalPages = data.total_pages || 1;

      const titleCount = document.getElementById("calendar-total-count");
      if (titleCount) {
        titleCount.textContent = `${data.total.toLocaleString()} total events`;
      }

      this.renderEvents();
      const scrollParent = container.closest(".view-content-body");
      if (scrollParent) scrollParent.scrollTop = 0;
    } catch (err) {
      console.error("Error loading calendar events:", err);
      container.innerHTML = `
        <div class="state-container">
          <div class="state-title" style="color: #d13438;">Error loading calendar</div>
          <div class="state-subtitle">${this.escapeHtml(err.message)}</div>
        </div>
      `;
    }
  },

  renderEvents() {
    const container = document.getElementById("calendar-agenda-container");
    if (!container) return;

    if (!this.events || this.events.length === 0) {
      container.innerHTML = `
        <div class="state-container">
          <svg class="state-icon" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <rect x="3" y="4" width="18" height="18" rx="2" ry="2"></rect>
            <line x1="16" y1="2" x2="16" y2="6"></line>
            <line x1="8" y1="2" x2="8" y2="6"></line>
            <line x1="3" y1="10" x2="21" y2="10"></line>
          </svg>
          <div class="state-title">No calendar events found</div>
          <div class="state-subtitle">No appointments or meetings found in this archive.</div>
        </div>
      `;
      return;
    }

    container.innerHTML = "";

    this.events.forEach((evt, idx) => {
      let dt = evt.timestamp ? new Date(evt.timestamp * 1000) : new Date(evt.date_str);
      const isDateValid = !isNaN(dt.getTime());

      const monthStr = isDateValid ? dt.toLocaleDateString([], { month: 'short' }) : "EVENT";
      const dayStr = isDateValid ? dt.getDate() : `${idx + 1}`;
      const timeStr = isDateValid ? dt.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) : "";
      const fullDateStr = isDateValid ? dt.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' }) : "";

      const card = document.createElement("div");
      card.className = "calendar-card";

      card.innerHTML = `
        <div class="calendar-date-box">
          <div class="calendar-date-month">${monthStr}</div>
          <div class="calendar-date-day">${dayStr}</div>
        </div>
        <div class="calendar-details">
          <div class="calendar-title">${this.escapeHtml(evt.subject || '(No Title)')}</div>
          <div class="calendar-meta-line">
            <span>
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align: -2px; margin-right: 4px;">
                <circle cx="12" cy="12" r="10"></circle>
                <polyline points="12 6 12 12 16 14"></polyline>
              </svg>
              ${fullDateStr} ${timeStr ? `&bull; ${timeStr}` : ''}
            </span>
            ${evt.organizer ? `
              <span>
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align: -2px; margin-right: 4px;">
                  <path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"></path>
                  <circle cx="12" cy="7" r="4"></circle>
                </svg>
                ${this.escapeHtml(evt.organizer)}
              </span>
            ` : ''}
          </div>
          ${evt.snippet ? `<div style="font-size: 13px; color: var(--mail-snippet-text); margin-top: 6px; line-height: 1.4;">${this.escapeHtml(evt.snippet)}</div>` : ''}
          <div style="margin-top: 10px;">
            <button class="btn-secondary open-event-btn" style="font-size: 11px; padding: 3px 8px;">
              View Meeting Details &rarr;
            </button>
          </div>
        </div>
      `;

      card.querySelector(".open-event-btn")?.addEventListener("click", () => {
        this.openEventDetail(evt.folder_path, evt.msg_index, evt.pst_path || null);
      });
      container.appendChild(card);
    });

    // Pagination
    if (this.totalPages > 1) {
      const pagEl = document.createElement("div");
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
          this.loadEvents();
        }
      };
      nextBtn.onclick = () => {
        if (this.currentPage < this.totalPages) {
          this.currentPage++;
          this.loadEvents();
        }
      };

      container.appendChild(pagEl);
    }
  },

  async openEventDetail(folderPath, msgIndex, pstPath = null) {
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
