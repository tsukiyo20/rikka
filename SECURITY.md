# Security Policy

Rikka controls system input, synchronizes clipboards, and transfers files across computers on a local network. Because of these permissions, we take security issues seriously.

## Supported Versions

During the pre-1.0 beta phase, security fixes are applied to the latest release on `main` and the latest beta build.

| Version | Supported |
| --- | --- |
| Latest release / beta (`0.1.6-beta.*`) | Yes |
| Older beta builds | No — please upgrade to the latest release |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, discussions, or pull requests.**

Instead, report them privately using **GitHub Private Vulnerability Reporting**:

1. Open the repository’s **Security** tab on GitHub: <https://github.com/tsukiyo20/rikka/security/advisories/new>
2. Provide a clear description of the vulnerability, affected OS and app versions, reproduction steps, and potential impact.
3. If you attach diagnostic logs, remove any personal data, device names, IP addresses, or paths first. **Never** share your local SQLite database or identity key file.

## What to Expect

- We aim to acknowledge private reports within **72 hours**.
- Once confirmed, we will work on a fix and coordinate a disclosure timeline with you before publishing an advisory or release notes.

## Scope & Security Model

Please review [Privacy and permissions](docs/privacy.md) for Rikka’s threat model and expected behavior. Areas of particular interest include:

- Pairing verification, peer authentication, or QUIC transport encryption bypasses
- Unauthorized remote input injection, clipboard access, or file transfer acceptance
- Local identity key storage or update verification weaknesses
- Path traversal or arbitrary file write during file transfer or MSI/DMG updates

Out of scope:

- Physical access to an already unlocked computer or compromise of the host OS account
- Actions performed by a peer that the user explicitly paired and granted permission to
