# Nakamas • Preview 9 engineering guide

## Πώς να διαβάσεις αυτόν τον οδηγό

Το Nakamas χωρίζει την κλήση σε δύο φάσεις. Στην πρώτη, οι δύο εφαρμογές ανταλλάσσουν τα στοιχεία που χρειάζονται για να συνδεθούν. Στη δεύτερη, το WebRTC μεταφέρει φωνή και μηνύματα. Ένα link που ανοίγει επιβεβαιώνει μόνο ένα μέρος της πρώτης φάσης. Η επιτυχία της κλήσης εξαρτάται και από τα δύο δίκτυα.

Για να καταλάβεις τον κώδικα, ακολούθησε μία συγκεκριμένη πράξη. Διάβασε πρώτα τι γίνεται όταν πατάς Invite, μετά πώς φτάνει η πρόσκληση στον φίλο σου και τέλος πώς ο ήχος από το μικρόφωνο γίνεται πακέτο και ξανά ήχος. Για να αλλάξεις κάτι, διάβασε τον πίνακα αρχείων και τις δοκιμές. Οι επόμενες ενότητες είναι στα αγγλικά για κοινή χρήση από προγραμματιστές και AI.

## 1. Product and architecture

This document describes the files in the Preview 9 distribution. The Cargo package version is an older internal identifier. Use the preview label and a source commit or archive checksum to identify a release.

The founder opens one temporary room. No account or persistent room service runs in this project. A desktop can host or join. A browser joins an internet link as a guest. Windows x64 is the packaged target. The two invitation methods have different capacity, trust and networking properties.

| Property | HTTPS invitation | NK2 desktop code |
|---|---|---|
| Capacity | Founder plus one guest | Up to ten desktops |
| Introductions | Go helper on host, temporary SSH tunnel and HTTPS API | Temporary TCP listener or separately supplied meeting service |
| Joining | Desktop helper or browser, explicit host approval | Desktop with compatible settings and a valid code |
| Normal route discovery | Google STUN, optional desktop servers | Host candidates by default, optional assisted mode |
| After setup | One WebRTC connection | A mesh of pairwise WebRTC connections |
| Founder leaves | The two-person call ends | Connected survivors can elect another coordinator |

Rust is used for desktop state, audio, Windows integration and peer connections. The egui interface is drawn by eframe with Glow. There is no Electron runtime. Go isolates the tunnel and web server from the UI process and embeds a browser client written in HTML, CSS and JavaScript. Users do not install Go, Rust or Node to run the Windows release.

### Source map

| Path | Read here when changing |
|---|---|
| Cargo.toml, Cargo.lock | Rust edition, feature flags, dependencies and locked graph |
| build.rs, assets/nakamas.rc | Windows executable icon resource 1, windres or rc.exe |
| assets/ | Fonts, licenses, editable logo SVG, raster icon and six horizontal theme strips in themes.png |
| src/main.rs | Runtime, native window size and icon, application creation |
| src/ui.rs | App state, dialogs, commands, themes, roster, speaking highlight and local chat |
| src/windows.rs | Tray icon, key polling and window actions |
| src/room.rs | Session, Cmd, View, Wire, Room, admission, moderation, membership and timers |
| src/transport.rs | Route, Link, ICE, Opus tracks, data channel handlers and connection cleanup |
| src/audio.rs | CPAL device streams, samples, Opus encoder, mixer and mic gate |
| src/signal.rs | SDP checks and pairwise check codes |
| src/invite.rs | NK2 ticket format and Noise exchange |
| src/mobile.rs | Starts the companion using pipes, also used for native desktop link join |
| quick/main.go | Host lifecycle, embedded page, API, encrypted signaling and QR |
| quick/tunnel.go | SSH connections, host pins, forwarding and provider URL parsing |
| quick/guest.go | Native URL parsing, authenticated payload handling, request polling and answer |
| quick/index.html, app.css, app.js | Browser setup, recovery, guest controls and WebRTC |
| src/tests.rs, inline Rust tests, quick/*_test.go, quick/browser-test.cjs | Local regression fixtures |

## 2. State, identity and concurrency

Start at main.rs. A multithreaded Tokio runtime stays entered while eframe owns the desktop event loop. App creates a Session and owns both CPAL streams. Session exposes channels and a shared Mixer. A single Room task serializes mutations through tokio::select!. UI actions send Cmd values. The UI drains View updates during repaint. WebRTC callbacks enqueue Event values. A separate bounded channel moves compressed microphone frames to a broadcast channel, from which each active link subscribes.

Keep network waits off the audio callback. Event queues have finite capacity. The UI and room use try_send in several paths, so transient status events can be dropped under load. A long awaited connection operation can delay other room actions. If adding reliability, distinguish authoritative state snapshots from disposable progress events.

Three different identifiers matter.

1. A room peer ID is a u64. The founder starts at zero. NK2 guests receive a higher generation prefix and a random low part. A link guest uses u64::MAX. An ID is scoped to a call and is not an authenticated user account.
2. A random local Link.id identifies one transport instance and one mixer lane. Incoming events are matched to this ID so callbacks from a closed link can be discarded.
3. Roster rows are local positions. The local user is #01. Remote rows are sorted by peer ID, starting at #02. Indices change after departure. Never transmit a row index as authority.

The coordinator is the lowest ID among this client and its open peers. In a fully connected mesh these views should agree. A partial partition can yield different views. There is no consensus protocol. A name is a display string. Name comparison and user confirmation cannot establish who physically operates a device.

## 3. Follow a link from creation to first audio

### Host

1. App::begin cleans the display name and room title, each limited to 20 characters. A blank room title becomes Nakamas. The room title is sent later through the data channel.
2. Cmd::Mobile calls internet_link for an empty room. A Route configures the peer connection. Standard internet mode supplies stun:stun.l.google.com:19302 unless replaced or relay-only. The local two-window option is incompatible with internet links.
3. Link::new adds the Opus track. Link::local(true) creates the ordered data channel named nakamas/1, generates an offer, sets it locally and waits up to 12 seconds for ICE gathering. This app exchanges complete descriptions instead of streaming candidate updates.
4. Mobile::start resolves NakamasMobile.exe next to the running desktop executable. The helper receives a single JSON line with the name, alternate-provider flag and nested offer. Pipe messages contain private data. Never copy them into logs.
5. The helper binds loopback on a temporary port, connects to Pinggy over SSH on TCP 443 or localhost.run on TCP 22, and forwards the temporary public endpoint to the local handler. Replacement tries the other provider first. The helper verifies provider SSH fingerprints. Review key changes with the provider before modifying pins.
6. It creates an independent random 32-byte ticket and 32-byte AES key. The URL fragment holds the two base64url values. The helper emits the full URL and QR to the parent. The invitation expires after about ten minutes. The initial HTTP GET normally omits the fragment. The guest application can read it.

### Guest and approval

A native guest uses Join with link. guest.go accepts HTTPS URLs on supported provider domains, validates key and ticket lengths, and declines redirects. A browser receives the embedded page. It reads the fragment, replaces the visible history entry and attempts microphone access after Join. Declining microphone access allows text and incoming audio where the browser permits playback.

The API accepts JSON POST requests at /api. Request, offer and answer payloads use AES-GCM with fresh 12-byte nonces and distinct authenticated labels. The encoding is base64url(nonce), a dot, then base64url(ciphertext with tag). Authentication of these payloads depends on possession of the invitation key. The routing tokens travel to the HTTPS endpoint. They are distinct from the key.

| Host state | Input | Result |
|---|---|---|
| waiting | Valid request with sealed guest name, ticket and fresh session token | Store the session digest in place of the ticket digest. Ask the desktop host to approve |
| requested | Poll with session token | Return status only |
| requested | Local approve line on stdin | Transition to approved |
| approved | Poll with session token | Return sealed offer |
| approved | Valid sealed answer | Notify host, mark answered, close the temporary service after a short grace period |

A claimed ticket cannot be reused for another valid request. If the wrong request arrives, revoke it and share a new invitation. Regeneration cannot undo data already disclosed. The browser builds its own RTCPeerConnection and uses the offered audio transceiver. The native helper instead passes the offer to Rust, which generates the answer. The desktop waits for the helper's joined signal before registering the new peer and processing queued connection events.

### What carries the conversation

ICE chooses a candidate pair. STUN helps discover network addresses. TURN can relay packets when supplied and reachable. The tunnel distributes invitations and signaling. WebRTC carries the live conversation, including in the case where TURN carries the encrypted packets. A reachable invitation and a viable media route are separate requirements. There is no included TURN account. The browser configures Google STUN. Desktop TURN settings are per device and do not send credentials to the guest.

## 4. NK2 and group calls

Ticket::decode checks prefix, size, expiry, secret length, compatible modes and targets. Base64url is encoding. Treat the whole NK2 value as private. It contains a random pre-shared key and normally includes candidate socket addresses. A ticket is valid for up to 600 seconds. Clock skew can invalidate it.

Pending::listen opens temporary TCP listeners on eligible interfaces. A matching guest uses Exchange::join. The Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s handshake binds ticket metadata in a prologue. The host supplies its ID and offer in the handshake response. The guest returns its ID and answer over the resulting Noise transport. The optional bridge pairs endpoints using a role byte and a hash of the shared secret. The bridge service is a separate dependency and its implementation is absent here.

For a new mesh member the coordinator tells existing members to introduce themselves. Introduce starts offer generation, Forward asks the coordinator to relay a description, and Via delivers the description. Each pair negotiates its own transport. At ten members a complete mesh has 45 connections and each sender has nine outgoing copies. Check bandwidth and CPU before raising the limit. The group has no central transcript or shared group ratchet. Trust in introductions and the coordinator still matters.

## 5. Voice, chat and verification

### Trace one speech frame

1. CPAL selects default devices. The input callback averages channels to mono and uses a sample accumulator to reach 48 kHz. A frame contains 960 samples, or 20 ms. The Opus encoder is configured for VoIP at 32 kbit/s. This excludes network overhead.
2. Mixer::allowed checks transmission, deafen and device fault. On Windows it also checks the configured push-to-talk key. The UI enables transmission only when a peer exists and the mic is enabled. The native keys are F8, F9, F10 and mouse buttons 4 and 5.
3. Encoded frames enter a small queue. A fanout task forwards them to each active Link. Each send task checks permission again before writing the 20 ms WebRTC sample. The media path uses the WebRTC audio track. Chat uses the data channel.
4. The receive task reads RTP and decodes Opus. A local per-link queue buffers samples. When it grows beyond 5,760 samples the next push clears the backlog. The output callback tries to lock the queues, sums available samples, clamps to the audio range and adapts to the output device. Silence is preferable to blocking that callback.
5. The desktop meter measures peak magnitude in percent. A value of at least two activates the row. The UI holds the indication for about 360 ms and clears it on mute. This is a level indicator. Background noise can trigger it. Multiple speakers can light up at once. The browser samples WebRTC audio energy about every 300 ms when the browser exposes those statistics.

Native audio does not implement a dedicated acoustic echo canceller, adaptive noise suppressor or speech recognition. Test with headphones before diagnosing feedback. A permissions prompt alone cannot establish that the correct device is producing audio.

### Data channel contract

Rust serde serializes Wire as externally tagged JSON. The channel name is nakamas/1. Binary channel payloads carry UTF-8. Browser code must also accept string messages. Examples below contain fictional data.

| Example | Meaning |
|---|---|
| `{"Hello":["Alice",false]}` | Display name and initial muted flag |
| `{"RoomName":"Night Shift"}` | Coordinator title, accepted once from the expected coordinator |
| `{"Text":"hello"}` | Plain application text inside the protected channel |
| `{"Mute":true}` | The sender reports its own microphone state |
| `{"Ping":42}` and `{"Pong":42}` | Pairwise timing probe and exact echo |
| `{"Kick":"17"}` | Coordinator removal of a room peer, encoded as a decimal string |
| `"Bye"` | Voluntary departure |

Introduce, Forward and Via are native mesh controls. Consult the Wire enum before editing their tuple fields. JavaScript Number cannot exactly represent every u64. The browser echoes ping digits without numeric conversion. Keep Kick IDs as strings. Unknown messages should have no side effects. Keep commands local to the text input. A remote Text containing a slash must never execute commands.

The room publishes roster snapshots roughly every 125 ms and sends periodic probes and greetings every 16 ticks. An initial room title can race the remote Open event. Sending the title again on first Hello closes that window. The desktop keeps up to 200 display rows in memory and the browser bounds history to 100 elements. These are local views. Joining does not download a transcript.

For verification, extract the SHA-256 DTLS certificate fingerprints from both descriptions, sort the two strings, concatenate, hash with SHA-256 and display the first six bytes in hex. The desktop separates the hex into groups. Compare all twelve hex digits separately with each peer using an independent trusted channel. This short comparison is meaningful only if the participants actually compare it and trust the endpoint code. It does not authenticate a display name, device owner or future meeting.

## 6. Moderation and layout

Follow an example such as /mute #03. App::execute passes the argument to participant. It resolves a case-insensitive exact name, optional @ prefix, or numbered row. Duplicate names require a number. The resulting Cmd::Listen carries the peer ID. Room::listen resolves that transport, removes its mixer lane immediately and records silenced. Packets may still arrive. Other people can still hear that speaker. Unmute creates a fresh queue. Nobody can turn on another device's mic through these commands.

For /kick, the dialog remembers the ID and displays the check code. Recheck the target before confirming. Room::kick independently checks local leadership and an open target. It stops sending local audio to that link and removes the mix lane. It sends a Kick to the mesh and the target, drops the target from active routing, invalidates the pending desktop invitation and retains the detached transport for 750 ms to allow the final control frame to leave. A receiving desktop checks the sender against its view of the coordinator. A removed client drops its links and clears the room UI. A browser guest uses the reserved maximum u64 identifier and closes the call on the matching command. Other current clients close their links to the target.

Removal is a cooperative protocol. It cannot revoke previously received data. Older clients may ignore the command. A network split or missed delivery can leave a separate connection alive. There is no permanent identity ban. Use a new room when the trust boundary changes.

The desktop theme order is defined by NAMES and palette. Amber, Classic and Modern are color palettes. Cyberpunk uses sky(). Dragon, Tokyo Drift, Nakamas, Manga, Arcade and Hacker use consecutive horizontal strips from the six-row atlas. The room banner spans the view above the title and status. The roster and message bounds are derived from the remaining height. If replacing the atlas, preserve row order and review the sampling padding and thumbnail UV calculations. The executable icon, taskbar image and tray resource come from the ICO, PNG and resource script. Changing the SVG alone will not change a release.

## 7. Build and verify

### Windows x64 development path

Work from the directory containing Cargo.toml. Install a Rust toolchain supporting edition 2024, Windows C++ build tools and SDK with rc.exe, CMake and Go compatible with quick/go.mod. Open an x64 Developer PowerShell with these tools on PATH. Node is only needed for the browser stub test. Check the installed tool versions against the lockfiles and security advisories before publishing a release.

```powershell
cargo test --locked
cargo build --locked --release
if ($LASTEXITCODE -ne 0) { throw "Desktop build failed" }
Push-Location quick
go test -buildvcs=false ./...
go build -buildvcs=false -trimpath -ldflags="-s -w" -o ../target/release/NakamasMobile.exe .
if ($LASTEXITCODE -ne 0) { throw "Helper build failed" }
Pop-Location
node --check quick/app.js
node quick/browser-test.cjs
Get-FileHash target/release/nakamas.exe
Get-FileHash target/release/NakamasMobile.exe
```

Check every test result before releasing. Keep the two executables together. On Windows the lowercase Cargo output name is equivalent to Nakamas.exe. Run only the desktop executable. Include the third-party notices when packaging. An absent companion affects internet invitations. A stale companion can serve old HTML even if the Rust executable has been rebuilt.

### Actual Preview 9 build environment

The release was cross-compiled on Linux with Rust 1.94.0, x86_64-pc-windows-gnu, MinGW-w64 and Go 1.24.4. These describe the build used here, not a recommendation to stay on an old toolchain. The Windows MSVC path above requires its own validation. On Linux, native tests also require ALSA development files, pkg-config and a working Opus build or library. Cross builds need the target standard library, MinGW C/C++ toolchain, windres, CMake and a build tool such as Make. Rebuild both binaries from a clean trusted checkout.

```bash
rustup target add x86_64-pc-windows-gnu
export CARGO_PROFILE_RELEASE_OPT_LEVEL=1
export RUSTFLAGS="--remap-path-prefix=$PWD=nakamas --remap-path-prefix=$HOME/.cargo=cargo --remap-path-prefix=$HOME/.rustup=rustup --remap-path-prefix=/tmp=build"
export CFLAGS_x86_64_pc_windows_gnu="-ffile-prefix-map=$PWD=nakamas -ffile-prefix-map=$HOME/.cargo=cargo"
cargo build --locked --release --target x86_64-pc-windows-gnu
out="$PWD/target/x86_64-pc-windows-gnu/release"
(cd quick && GOOS=windows GOARCH=amd64 go build -buildvcs=false -trimpath -ldflags="-s -w" -o "$out/NakamasMobile.exe" .)
```

The build script handles the Windows icon. Source path remapping reduces incidental build-machine details. A clean rebuild may differ at the byte level due to compilers, native libraries and timestamps.

### Test coverage and manual gates

- Run cargo test --locked on Linux. Tests use loopback and generated audio. The UI tests render egui shapes without a real Windows window. Check room title reception, duplicate target handling, mute isolation, kick authorization, conversation continuity, founder departure and the ten-client mesh.
- Run go test -buildvcs=false ./... inside quick. The fixtures cover URL restrictions, signaling, token replay and tunnel handling. Run node quick/browser-test.cjs for command parsing, room title and removal using stubs. The stubs cannot prove microphone permissions, mobile playback or public tunnel access.
- The Rust forced_turn test is ignored by default. It expects a separate local TURN server at UDP 127.0.0.1 port 34789, a matching meeting service at TCP 127.0.0.1 port 34987 and temporary TURN_USER and TURN_PASS environment variables. No such services ship here. Run cargo test --locked forced_turn -- --ignored only with those fixtures. Never commit their credentials.
- On actual Windows, use a fresh folder and two machines on separate home networks. Test link creation, approval, two-way speech, typing, mute, kick, tray restoration and leaving. On a phone repeat on Wi-Fi and mobile data, including microphone denied, secondary playback tap, browser backgrounding and return. Test ten-person UI at minimum size with long names. Record only outcomes and sanitized errors.

### Diagnose by symptom

| Symptom | First check |
|---|---|
| No URL appears | Companion placement, outbound tunnel connectivity, current provider keys and errors |
| URL fails before Join | Tunnel lifetime, interstitial, network filtering, original fragment and replacement link |
| Approval works but connection fails | ICE candidate availability, firewall, NAT or TURN configuration |
| Text works but sound does not | Mic permissions, selected OS devices, push-to-talk, local mute, deafen, playback gesture and audio statistics |
| Speaker row stays lit | Actual input noise, remote muted flag and the short visual hold |
| Wrong participant is selected | Current local row number, duplicate names and the check code before confirmation |

## 8. Reconstruction plan for a future developer or AI

Use the lockfiles and tests as the baseline. Rebuilding the source is much more reliable than regenerating a network protocol from prose. If the code must be reimplemented, work in the following order.

1. Draw the lobby, room, chat and roster from fake snapshots. Test the smallest window before connecting real devices.
2. Define local commands, room events and the JSON wire contract separately. Write fixtures for malformed input and large numeric IDs. Test duplicate names and command-like incoming text.
3. Connect two loopback WebRTC peers with the same Opus and data channel settings. Confirm both check codes match, then prove two-way text and generated tone delivery with no microphone.
4. Add device capture, mixer and output. Verify deafen, per-peer mute, push-to-talk and immediate transmission shutdown on device errors.
5. Implement NK2 admission using a maintained Noise implementation. Preserve the prologue field order. Test expired tickets, message tampering, retries and coordinator handover.
6. Implement the desktop mesh introductions, limits and moderation. Test with three people before scaling to ten. Exercise a non-coordinator kick attempt, a disconnect during confirmation and loss of the original host.
7. Implement temporary web signaling behind a local fixture. Test one-time use, host approval, origin checks, replay, malformed values and cancellation. Add provider integration after the local tests pass.
8. Add browser microphone and text-only handling. Test cross-language encoding using synthetic data and a real browser. Verify end-of-call cleanup on both parties.
9. Recreate release resources and notices. Repeat clean builds, scan archives, test separate real networks and document any gaps. Obtain a security review before advertising use for sensitive communications.

### Suggested starting prompt for another AI

> Read README.md, SECURITY.md, GUIDE.md, AGENTS.md and the locked manifests. Trace the requested behavior from App to Room to Link and the browser before editing. Explain the affected trust boundaries and compatibility implications. Preserve the desktop interface, short-lived invitation model and local-only command execution. Add a regression test that fails before the change. Implement the smallest complete change, run the applicable checks and report exact outcomes, untested paths and release contents. Never use real invitations, credentials, personal chat or voice recordings as fixtures.

Protocol changes deserve a versioning plan. Review the browser and both Rust peers together. Preserve unknown-message handling and do not silently downgrade encryption or switch a user out of relay-only mode. Update this document whenever the code changes those assumptions.
