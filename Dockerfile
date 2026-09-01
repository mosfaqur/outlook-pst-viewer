FROM python:3.11-slim

LABEL maintainer="Mosfaqur <musfiq@gmail.com>"
LABEL description="Outlook PST Web Viewer - Modern Web Interface for Large Outlook Archives"

ENV DEBIAN_FRONTEND=noninteractive
ENV PYTHONUNBUFFERED=1
ENV PST_SEARCH_PATHS="/data,/root,/app"
ENV PST_DB_PATH="/data/pst_index.db"

# Install system dependencies
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    libpff-dev \
    pypff-tools \
    python3-pypff \
    libreoffice-core-nogui \
    libreoffice-writer \
    libreoffice-calc \
    libreoffice-impress \
    poppler-utils \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt

COPY . .

RUN mkdir -p /data /tmp/pst_preview_cache

VOLUME ["/data"]

EXPOSE 80

CMD ["uvicorn", "app:app", "--host", "0.0.0.0", "--port", "80"]
