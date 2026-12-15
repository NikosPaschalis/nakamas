# Working on Nakamas

Read README.md, GUIDE.md and SECURITY.md before editing. Check source and locked versions if the documentation drifts. Preserve the native desktop, optional browser guest, no account requirement, single temporary room and private default handling of messages.

- Keep UI, room state, transport and audio separate. Never block audio callbacks with network work.
- Treat links, tokens, SDP, chat and audio as private. Use generated fixtures. Never print live payloads.
- Resolve a participant against the current roster, then use a stable peer ID. Recheck authority inside the room loop. Never allow a remote peer to enable another person's microphone.
- Update the Rust and browser protocols together. Preserve 64-bit values. Test unknown messages, disconnects, denied microphone and duplicate names.
- Run the local checks in GUIDE.md. List skipped or unavailable checks. Keep release archives and target outside version control.
