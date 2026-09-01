/**
 * api.js - API client for Outlook PST Viewer Backend
 */

const API = {
  async getStatus() {
    const res = await fetch("/api/status");
    if (!res.ok) throw new Error("Failed to fetch status");
    return await res.json();
  },

  async getPSTs() {
    const res = await fetch("/api/psts");
    if (!res.ok) throw new Error("Failed to fetch PSTs");
    return await res.json();
  },

  async selectPST(pstPath) {
    const res = await fetch("/api/psts/select", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ pst_path: pstPath })
    });
    if (!res.ok) {
      const err = await res.json();
      throw new Error(err.detail || "Failed to switch PST");
    }
    return await res.json();
  },

  async uploadPST(file, onProgress) {
    const formData = new FormData();
    formData.append("file", file);

    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open("POST", "/api/psts/upload");

      if (xhr.upload && onProgress) {
        xhr.upload.onprogress = (e) => {
          if (e.lengthComputable) {
            const percent = (e.loaded / e.total) * 100;
            onProgress(percent);
          }
        };
      }

      xhr.onload = () => {
        if (xhr.status >= 200 && xhr.status < 300) {
          try {
            resolve(JSON.parse(xhr.responseText));
          } catch (e) {
            resolve({ success: true });
          }
        } else {
          reject(new Error(`Upload failed with status ${xhr.status}`));
        }
      };

      xhr.onerror = () => reject(new Error("Network error during upload"));
      xhr.send(formData);
    });
  },

  async getFolders() {
    const res = await fetch("/api/folders");
    if (!res.ok) throw new Error("Failed to fetch folders");
    return await res.json();
  },

  async getMessages({ folderPath, page = 1, pageSize = 50, sortBy = "timestamp", sortDir = "desc", filterType = "all", searchQuery = "" }) {
    const params = new URLSearchParams({
      folder_path: folderPath,
      page: page.toString(),
      page_size: pageSize.toString(),
      sort_by: sortBy,
      sort_dir: sortDir,
      filter_type: filterType
    });
    if (searchQuery && searchQuery.trim()) {
      params.append("search_query", searchQuery.trim());
    }

    const res = await fetch(`/api/messages?${params.toString()}`);
    if (!res.ok) throw new Error("Failed to fetch messages");
    return await res.json();
  },

  async getMessageDetail(folderPath, msgIndex) {
    const params = new URLSearchParams({
      folder_path: folderPath,
      msg_index: msgIndex.toString()
    });
    const res = await fetch(`/api/messages/detail?${params.toString()}`);
    if (!res.ok) throw new Error("Failed to fetch message detail");
    return await res.json();
  },

  async globalSearch({ query, folderPath = null, hasAttachment = null, dateFrom = null, dateTo = null, page = 1, pageSize = 50 }) {
    const params = new URLSearchParams({
      q: query,
      page: page.toString(),
      page_size: pageSize.toString()
    });
    if (folderPath) params.append("folder_path", folderPath);
    if (hasAttachment !== null) params.append("has_attachment", hasAttachment.toString());
    if (dateFrom) params.append("date_from", dateFrom.toString());
    if (dateTo) params.append("date_to", dateTo.toString());

    const res = await fetch(`/api/search?${params.toString()}`);
    if (!res.ok) throw new Error("Search failed");
    return await res.json();
  },

  async search(params) {
    return await this.globalSearch(params);
  },

  async toggleFlag(folderPath, msgIndex, isFlagged) {
    const res = await fetch("/api/messages/flag", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        folder_path: folderPath,
        msg_index: msgIndex,
        is_flagged: isFlagged
      })
    });
    return await res.json();
  },

  async toggleRead(folderPath, msgIndex, isRead) {
    const res = await fetch("/api/messages/read", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        folder_path: folderPath,
        msg_index: msgIndex,
        is_read: isRead
      })
    });
    return await res.json();
  },

  async getCalendarEvents(page = 1, pageSize = 100, search = "") {
    const params = new URLSearchParams({
      page: page.toString(),
      page_size: pageSize.toString()
    });
    if (search) params.append("search", search);
    const res = await fetch(`/api/calendar?${params.toString()}`);
    if (!res.ok) throw new Error("Failed to fetch calendar events");
    return await res.json();
  },

  async getContacts(page = 1, pageSize = 100, search = "") {
    const params = new URLSearchParams({
      page: page.toString(),
      page_size: pageSize.toString()
    });
    if (search) params.append("search", search);
    const res = await fetch(`/api/contacts?${params.toString()}`);
    if (!res.ok) throw new Error("Failed to fetch contacts");
    return await res.json();
  },

  async getAttachments({ query = "", fileType = "", extension = "", folderPath = "", page = 1, pageSize = 50 }) {
    const params = new URLSearchParams({
      page: page.toString(),
      page_size: pageSize.toString()
    });
    if (query) params.append("query", query);
    if (fileType) params.append("file_type", fileType);
    if (extension) params.append("extension", extension);
    if (folderPath) params.append("folder_path", folderPath);

    const res = await fetch(`/api/attachments/all?${params.toString()}`);
    if (!res.ok) throw new Error("Failed to fetch attachments");
    return await res.json();
  },

  async triggerReindex() {
    const res = await fetch("/api/index/start?force=true", { method: "POST" });
    return await res.json();
  }
};
