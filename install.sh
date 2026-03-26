#!/bin/bash

set -e

echo "Building cc-statusline..."
cargo build --release

echo "Installing to ~/.local/bin..."
mkdir -p ~/.local/bin
cp target/release/cc-statusline ~/.local/bin/
chmod +x ~/.local/bin/cc-statusline

echo ""
echo "✓ Installation complete!"
echo ""
echo "Add this to your .claude/settings.json:"
echo ""
echo '  "statusLine": {'
echo '    "type": "command",'
echo '    "command": "~/.local/bin/cc-statusline",'
echo '    "padding": 0'
echo '  }'
echo ""
