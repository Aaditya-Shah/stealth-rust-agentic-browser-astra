# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| 0.1.0   | :white_check_mark: |
| < 0.1.0 | :x: |

## Reporting a Vulnerability

Please do not open public GitHub issues for security vulnerabilities.

If you discover a security issue, please contact the maintainer directly (e.g., via GitHub Sponsors or the repository's contact methods) with:

- A description of the vulnerability
- Steps to reproduce it
- The affected version(s) and platform(s)
- Any possible mitigations

We will acknowledge your report within 5 business days, investigate, and work with you on a fix and disclosure timeline.

## Security notes for Aster

- Aster is a browser shell built on the OS web engine (WebView2 on Windows, WebKitGTK on Linux). Security fixes for web content come from OS updates to those engines.
- The interface runs under a strict Content-Security-Policy and only accepts IPC from its own origin.
- Content webviews are treated as untrusted: pages can send only four whitelisted message types.
- Extensions are unpacked with path-traversal, symlink, size and file-count checks.
