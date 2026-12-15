# Security and privacy • Preview 9

## Scope

This is a peer-to-peer prototype for people who trust one another. It has no independent security audit, account identity, hardware attestation, permanent ban list or guarantee of anonymity. Avoid relying on it for high-risk conversations. A recipient, compromised endpoint, stolen unlocked phone or hostile client can copy or record content.

## What to protect

- Treat every complete link, QR code and NK2 string as a bearer secret. A link includes a ticket and an encryption key. An NK2 code contains a secret and can include reachable network addresses. Regenerate an exposed invite immediately. If someone already joined, end the call and create a fresh room.
- A display name is self-selected. Confirm identity independently and compare pairwise verification codes on a trusted channel. Stop on any mismatch. The same browser serving the client code can also alter displayed checks if compromised.
- Use temporary TURN credentials. Never hard-code them or put them in invitations, screenshots or issues. The relay authenticates this PC. Changing route settings on one PC does not enforce a room-wide policy.
- Chat, names and voice buffers are in process memory. The desktop stores the theme name on disk. Leaving clears the local chat view. Other peers, clipboard history, RAM, swap, browser state, URL sharing tools, diagnostics and operating system artifacts are outside that promise. Clearing a view is not secure erasure.
- Direct peers may see network addresses. Tunnel providers handle HTTPS and can observe connection metadata and API tokens. With honest client code the signaling payload is encrypted separately. A provider capable of altering the browser page can access the invitation fragment or microphone after permission. Prefer a trusted native build on both machines. STUN and TURN providers observe network metadata. Timing and traffic volume remain visible.
- Coordinator decisions are local to the connected mesh. Kick is best effort. A disconnected, outdated or modified client may miss or ignore it. Do not rely on kick to regain confidentiality. Start a new room with verified participants if necessary.

## Before publishing

Use only the clean source tree. Review staged files and all prior commits separately. Exclude local settings, keys, captures, clipboard contents, invitations, bug reports with connection data, logs and build folders. Git ignore patterns do not remove previously tracked files. Revoke exposed credentials promptly. Check secret scanning, dependency alerts and current supported toolchains. Keep notices, review original artwork and third-party rights, and choose a project license intentionally. Publish binaries separately after verifying their provenance. The preview binaries are unsigned.

For reports use a private channel agreed with the maintainer. Describe affected versions and a minimal reproduction with dummy data. Do not post real secrets or personal details. Configure private vulnerability reporting before opening a public repository.
