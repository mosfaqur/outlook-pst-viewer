#!/usr/bin/env bash
# ==============================================================================
# Outlook PST Web Viewer - Automated 1-Click Installer
# Supported OS: Ubuntu 20.04+, Debian 11+, RHEL/Rocky 8+
# ==============================================================================

set -e

INSTALL_DIR="/opt/outlook-pst"
DATA_DIR="/root"

echo "=================================================================="
echo "    Installing Outlook PST Web Viewer on $(hostname)"
echo "=================================================================="

# 1. Detect OS & Install Dependencies
if [ -f /etc/debian_version ]; then
    echo "[1/5] Installing Debian/Ubuntu system packages..."
    apt-get update -y
    apt-get install -y --no-install-recommends \
        python3 python3-pip python3-venv \
        libpff-dev pypff-tools python3-pypff \
        libreoffice-core-nogui libreoffice-writer libreoffice-calc libreoffice-impress \
        poppler-utils curl rsync
elif [ -f /etc/redhat-release ]; then
    echo "[1/5] Installing RHEL/Rocky system packages..."
    dnf install -y epel-release || true
    dnf install -y python3 python3-pip libreoffice-headless poppler-utils curl rsync
else
    echo "Unsupported OS. Please install Python 3.9+, pypff, and LibreOffice manually."
fi

# 2. Setup Application Directory
echo "[2/5] Setting up application directory in $INSTALL_DIR..."
mkdir -p "$INSTALL_DIR"
mkdir -p /tmp/pst_preview_cache

# Copy files
cp -r app.py indexer.py pst_parser.py merge_psts.py requirements.txt static "$INSTALL_DIR/"

# 3. Install Python Dependencies
echo "[3/5] Installing Python dependencies..."
python3 -m pip install --upgrade pip
python3 -m pip install -r "$INSTALL_DIR/requirements.txt" || {
    echo "Note: If pypff-python fails to compile, ensure libpff-dev / python3-pypff is installed."
}

# 4. Configure Systemd Service
echo "[4/5] Configuring systemd background service..."
if [ -f systemd/outlook-pst.service ]; then
    cp systemd/outlook-pst.service /etc/systemd/system/outlook-pst.service
    systemctl daemon-reload
    systemctl enable outlook-pst.service
    systemctl restart outlook-pst.service
    echo "[OK] Service outlook-pst.service enabled and started on port 80."
fi

# 5. Done
echo "[5/5] Installation complete!"
echo "=================================================================="
echo "  Outlook PST Web Viewer is running!"
echo "  Access the web interface at: http://$(hostname -I | awk '{print $1}')/"
echo "  Place your .pst files into /root or /opt/outlook-pst to browse them."
echo "=================================================================="
