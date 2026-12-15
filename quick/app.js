"use strict";
const el = id => document.getElementById(id);
let initialURL = location.href;
history.replaceState(null, "", "/");
const encode = bytes => btoa(String.fromCharCode(...bytes)).replaceAll("+","-").replaceAll("/","_").replaceAll("=","");
const decode = s => Uint8Array.from(atob(s.replaceAll("-","+").replaceAll("_","/")), c => c.charCodeAt(0));
const random = () => encode(crypto.getRandomValues(new Uint8Array(32)));
const utf = new TextEncoder();
const hash = async s => new Uint8Array(await crypto.subtle.digest("SHA-256", utf.encode(s)));
const statusText = s => el("status").textContent = s;
el("notice").textContent="Preview · Page delivered by Pinggy or localhost.run. Uses Google STUN.";
const iceServers = [{urls:"stun:stun.l.google.com:19302"}];
let token, secret;
let key, stream, peer, channel, nickname, friend, timer, stopped = false;
let silenced=false;
let remoteStream, connected = false, audioTimer, previousAudio;
function loadInvite(value) {
    if (!window.isSecureContext) {
        statusText("Open the original HTTPS link in a browser.");
        return;
    }
    let url;
    try { url = new URL(value.trim()); } catch {}
    const fields = new URLSearchParams(url?.hash.slice(1));
    const valid = name => /^[a-zA-Z0-9_-]{43}$/.test(fields.get(name) || "");
    if (url?.origin !== location.origin || !valid("ticket") || !valid("key")) {
        statusText("Invite missing or incomplete. Scan the same QR again or paste the original link for this room.");
        el("recover").hidden = false;
        return;
    }
    token = fields.get("ticket");
    secret = fields.get("key");
    el("recover").hidden = true;
    el("setup").hidden = false;
    statusText("Join a private call");
}
el("restore").onclick = () => {
    loadInvite(el("original").value);
    el("original").value = "";
};
loadInvite(initialURL);
initialURL = "";
window.addEventListener("hashchange", () => {
    const next = location.href;
    history.replaceState(null, "", "/");
    if (!token && !stopped) loadInvite(next);
});

async function api(action, extra = {}) {
    const headers = {"Content-Type":"application/json"};
    if (/\.pinggy(?:-free)?\./.test(location.hostname)) headers["X-Pinggy-No-Screen"] = "1";
    const response = await fetch("/api", {
        method:"POST", headers, body: JSON.stringify({action,token,...extra}),
        cache:"no-store", redirect:"error"
    });
    if (response.status === 403 || response.status === 409)
        throw Error("Invite closed or already used. Ask for a new link.");
    if (!response.ok || !response.headers.get("content-type")?.includes("application/json"))
        throw Error("The phone could not reach Nakamas. Check that the host still has the room open.");
    return response.json();
}

async function seal(label, value) {
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const data = await crypto.subtle.encrypt({name:"AES-GCM",iv,additionalData:utf.encode(label)},
        key,utf.encode(JSON.stringify(value)));
    return encode(iv)+"."+encode(new Uint8Array(data));
}

async function openMessage(label, value) {
    const [iv, payload] = value.split(".");
    const data = await crypto.subtle.decrypt({name:"AES-GCM",iv:decode(iv),additionalData:utf.encode(label)},
        key,decode(payload));
    return JSON.parse(new TextDecoder().decode(data));
}

function end(reason) {
    if (stopped) return;
    stopped = true;
    token=secret=key=null;
    for (const id of ["room","self","other","check"]) el(id).textContent="";
    el("original").value="";
    el("name").value="";
    clearInterval(audioTimer);
    clearTimeout(timer);
    clearTimeout(deadline);

    stream?.getTracks().forEach(t=>t.stop());
    peer?.close();
    el("audio").srcObject = null;
    el("history").replaceChildren();
    el("message").value = "";
    for (const id of ["setup","call","mute","leave"]) el(id).hidden = true;
    statusText(reason);
}
let deadline;
const fail = err => end(err.message || "Connection failed.");
el("leave").onclick = () => end("Room closed.");
window.addEventListener("pagehide",()=>end("Left room."));
el("mute").onclick = () => {
    const track = stream.getAudioTracks()[0];
    track.enabled = !track.enabled;
    if (channel?.readyState==="open") channel.send(JSON.stringify({Mute:!track.enabled}));
    el("mute").textContent = track.enabled ? "Mute" : "Unmute";
};
async function play() {
    const audio = el("audio");
    if (stopped || !remoteStream) return;
    audio.muted = silenced;
    try {
        await audio.play();
        el("play").textContent = "Resume sound";
    } catch {
        el("play").textContent = "Enable sound";
    }
}
el("play").onclick = () => {
    el("audio").srcObject = remoteStream;
    play();
};
document.addEventListener("visibilitychange", () => {
    if (!document.hidden && connected) play();
});

async function audioStatus() {
    if (!connected || stopped) return;
    const stats = await peer.getStats();
    const current = { sent:0, received:0, energy:0, mic:0 };
    for (const row of stats.values()) {
        if ((row.kind || row.mediaType) !== "audio") continue;
        if (row.type === "outbound-rtp") current.sent += row.packetsSent || 0;
        if (row.type === "inbound-rtp") {
            current.received += row.packetsReceived || 0;
            current.energy += row.totalAudioEnergy || 0;
        }
        if (row.type === "media-source") current.mic += row.totalAudioEnergy || 0;
    }
    const last = previousAudio || {sent:0,received:0,energy:0,mic:0};
    previousAudio = current;
    const track = stream?.getAudioTracks()[0];
    const dt=Math.max(.1,(performance.now()-(last.at || 0))/1000);
    current.at=performance.now();
    el("self").classList.toggle("live",Boolean(track?.enabled && !track.muted && current.mic-last.mic>dt*0.00006));
    el("other").classList.toggle("live",!silenced && current.energy-last.energy>dt*0.00006);
    const mic = !track || track.readyState === "ended" ? "unavailable" :
        !track.enabled ? "muted" : track.muted ? "interrupted" :
        current.sent === last.sent ? "no packets" :
        current.mic > last.mic ? "sending voice" : "sending";
    const sound = silenced ? "muted for you" : el("audio").paused ? "tap Enable sound" :
        current.received === last.received ? "no packets" :
        current.energy > last.energy ? "receiving voice" : "receiving";
    el("levels").textContent = "Mic · " + mic + "   /   PC · " + sound;
    el("play").textContent = el("audio").paused ? "Enable sound" : "Resume sound";
}
function line(name, text) {
    const row = document.createElement("p");
    const author = document.createElement("b");
    author.textContent = name+" ";
    row.append(author,document.createTextNode(text));
    const list = el("history");
    list.append(row);
    if (list.childElementCount > 100) list.firstChild.remove();
    list.scrollTop = list.scrollHeight;
}
document.querySelector("form").onsubmit = event => {
    event.preventDefault();
    const text = el("message").value.trim();
    if (text && channel?.readyState === "open") {
        if (text.startsWith("/") || /#ticket=|NK[12]\./.test(text)) {
            const [action,...words]=text.split(/\s+/);
            const arg=words.join(" ");
            const target=arg.replace(/^@/,"").toLowerCase();
            if (action==="/users") line("+","#01 "+nickname+" · me / #02 "+friend);
            else if (action==="/leave") end("Left room.");
            else if (action==="/clear") el("history").replaceChildren();
            else if (action==="/mute" || action==="/unmute") {
                if (!arg) {
                    const track=stream?.getAudioTracks()[0];
                    if (track && (action==="/mute" || !track.enabled)) el("mute").click();
                    if (!track) line("+","Microphone unavailable.");
                } else if (arg==="#02" || target===friend.toLowerCase()) {
                    silenced=action==="/mute";
                    el("audio").muted=silenced;
                    line("+",friend+(silenced?" muted for you":" audible again"));
                } else line("+","Use /users to check the name or /mute #02.");
            } else if (action==="/kick") line("+","Only the desktop coordinator can kick.");
            else if (action==="/help") line("+","/users · /mute · /unmute · /mute #02 · /unmute #02 · /clear · /leave");
            else line("+","Message withheld. Check /help and keep invites private.");
            el("message").value="";
            return;
        }
        channel.send(JSON.stringify({Text:text}));
        line("me",text);
        el("message").value = "";
    }
};
function attach(dc) {
    channel = dc;
    dc.binaryType = "arraybuffer";
    dc.onmessage = event => {
        const raw = typeof event.data === "string" ? event.data : new TextDecoder().decode(event.data);
        // Keep 64-bit ping tokens intact across JavaScript's integer precision limit.
        if (/^\{"Ping":\d+\}$/.test(raw)) {
            dc.send(raw.replace('"Ping"', '"Pong"'));
            return;
        }
        try {
            const msg = JSON.parse(raw);
            if (typeof msg.RoomName === "string") {
                const title = Array.from(msg.RoomName.replace(/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, "")).slice(0,20).join("").trim();
                if (title && el("room").hidden) { el("room").textContent=title; el("room").hidden=false; }
            }
            if (msg.Kick==="18446744073709551615") return end("The coordinator removed you from the room.");
            if (msg === "Bye") end("Call ended.");
            if (typeof msg.Text === "string") line(friend,msg.Text.slice(0,800));
        } catch { return; }
    };
    dc.onclose = () => end("Call ended.");
    dc.onopen = async () => {
        if (stopped || connected) return;
        connected = true;
        clearTimeout(deadline);
        dc.send(JSON.stringify({Hello:[nickname,!stream?.getAudioTracks()[0]?.enabled]}));
        statusText("Connected · "+friend);
        el("self").textContent=nickname+" · me";
        el("other").textContent=friend;
        el("call").hidden = false;
        play();
        audioTimer = setInterval(() => audioStatus().catch(() => clearInterval(audioTimer)), 300);
        const fp = d => d.sdp.match(/a=fingerprint:sha-256 ([A-Fa-f0-9:]+)/i)[1];
        const code = await hash([fp(peer.localDescription),fp(peer.remoteDescription)].sort().join(""));
        el("check").textContent = "Verify · "+Array.from(code.slice(0,6),n=>n.toString(16).padStart(2,"0")).join("").toUpperCase();
    };
    if (dc.readyState === "open") dc.onopen();
}
function preparePeer() {
    peer = new RTCPeerConnection({iceServers});
    peer.onconnectionstatechange = () => {
        if (peer.connectionState === "failed") end("No direct path. Try the same Wi-Fi.");
    };
    peer.ontrack = event => {
        if (event.track.kind !== "audio") return;
        remoteStream = event.streams[0] || new MediaStream([event.track]);
        event.track.onunmute = play;
        el("audio").srcObject = remoteStream;
        play();
    };
    // addTrack lets the answer reuse the host's offered audio section.
    // A pre-created transceiver can remain unassociated with the incoming offer.
    const mic = stream?.getAudioTracks()[0];
    if (mic) peer.addTrack(mic, stream);
    peer.ondatachannel = event => attach(event.channel);
}
async function localDescription() {
    await peer.setLocalDescription(await peer.createAnswer());
    if (peer.iceGatheringState !== "complete") {
        await new Promise(resolve => {
            const timeout = setTimeout(resolve,8000);
            peer.onicegatheringstatechange = () => {
                if (peer.iceGatheringState === "complete") { clearTimeout(timeout); resolve(); }
            };
        });
    }
    return peer.localDescription.toJSON();
}
function connecting() {
    statusText("Connecting…");
    clearTimeout(deadline);
    deadline = setTimeout(()=>end("No direct path. Try the same Wi-Fi."),30000);
}
async function poll() {
    if (stopped || connected) return;
    const {state,message} = await api("poll");
    if (stopped) return;
    if (state==="approved") {
        const offer = await openMessage("offer",message);
        friend = offer.name;

        connecting();
        preparePeer();
        await peer.setRemoteDescription(offer.sdp);
        const audio = peer.getTransceivers().find(t => t.mid !== null && t.receiver.track.kind === "audio");
        if (!audio) throw Error("No audio offered by the host.");
        const mic = stream?.getAudioTracks()[0];
        if (mic && audio.sender.track !== mic) await audio.sender.replaceTrack(mic);
        audio.direction = mic ? "sendrecv" : "recvonly";
        await api("answer",{message:await seal("answer",await localDescription())});
        token=secret=key=null;
        return;
    }
    timer = setTimeout(()=>poll().catch(fail),1000);
}
el("start").onclick = async () => {
    nickname = el("name").value.trim().slice(0,24);
    if (!nickname) nickname = "Guest";
    el("setup").hidden = true;
    el("leave").hidden = false;
    try {
        statusText("Allow microphone or decline for text only.");
        try { stream = await navigator.mediaDevices.getUserMedia({audio:true}); }
        catch { stream = null; }
        if (stopped) return stream?.getTracks().forEach(t=>t.stop());
        el("mute").hidden = !stream;
        if (!stream) el("badge").textContent += " · mic off";

        if (stopped) return;
        key = await crypto.subtle.importKey("raw",decode(secret),"AES-GCM",false,["encrypt","decrypt"]);
        secret=null;
        const session = random();
        await api("request",{message:await seal("request",{name:nickname}),session});
        token = session;
        statusText("Waiting for host approval…");
        deadline = setTimeout(()=>end("Invite expired."),600000);
        await poll();
    } catch (e) { fail(e); }
};
