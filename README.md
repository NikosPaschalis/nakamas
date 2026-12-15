# Nakamas • Desktop Preview 9

A small Windows voice and text app with a terminal interface. One temporary room, no registration. The desktop app uses Rust. A Go helper handles link invitations and serves the guest page. This is experimental software for trusted participants.

## Start a call

1. Extract the Windows release to a new folder. Keep both executables together. Open Nakamas.exe.
2. Enter a display name and optionally a room title. Choose **Start muted** if you prefer. Otherwise the microphone goes live when a peer connects.
3. Choose **Create room**, **Invite link**, then **Copy invite link**. Share privately. The invite is intended for one request within ten minutes.
4. The guest pastes the full URL into **Join with link** or opens it in a browser. Verify who requested access before you choose **Approve**. Compare **Encrypted · Check** codes over a separate trusted channel before discussing sensitive information.
5. For a LAN group, enable desktop codes in **Settings** before creating a room. Send each new member a fresh NK2 code. This mode has no separate approval screen. Anyone holding a valid code may join.

Internet links support two people. Desktop codes support up to ten participants including the founder. Free tunnels may be unavailable. A direct route can fail on restrictive networks. No TURN service is bundled. See [security and privacy](SECURITY.md) before sharing.

## Desktop commands

| Input | Effect |
|---|---|
| /help or /users | Show command hints or the local roster |
| /mute | Toggle your own microphone |
| /unmute | Clear self-mute. Deafen, device failure and push-to-talk still apply |
| /mute Alice or /mute #02 | Silence that person on this device. Text continues |
| /unmute @Alice or /unmute #02 | Restore their audio on this device |
| /kick #02 | Coordinator only. Check the name and code, then confirm removal |
| /deafen | Toggle all incoming sound and suspend microphone transmission |
| /host, /invite, /join, /leave | Manage a room or invitation |
| /clear | Clear your local chat display |
| /theme, /settings, /verify | Open the corresponding panels |

Use the full name including spaces. Names are case insensitive. Use numbers for duplicate names. Row #01 is you. Row numbers can change after someone leaves and differ between devices. The browser has a smaller set, listed by /help. For group moderation all participants should run Preview 9.

## Develop

See [GUIDE.md](GUIDE.md) for build commands, message flows, tests and a reconstruction plan. Keep the third-party notices when distributing. No license for original Nakamas code has been selected in this preview. Check rights to each theme before redistributing assets.
