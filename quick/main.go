package main

import (
	"bufio"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"embed"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"

	qr "github.com/skip2/go-qrcode"
)

//go:embed index.html app.js app.css
var assets embed.FS
var encoding = base64.RawURLEncoding

func token() string          { b := make([]byte, 32); rand.Read(b); return encoding.EncodeToString(b) }
func digest(s string) string { h := sha256.Sum256([]byte(s)); return encoding.EncodeToString(h[:]) }

func (s *service) handler() http.Handler {
	// Serve one document so script and style loads cannot receive a second interstitial.
	html, _ := assets.ReadFile("index.html")
	css, _ := assets.ReadFile("app.css")
	js, _ := assets.ReadFile("app.js")
	page := strings.Replace(string(html), `<link rel="stylesheet" href="/app.css">`, "<style>"+string(css)+"</style>", 1)
	page = strings.Replace(page, `<script src="/app.js"></script>`, "<script>"+string(js)+"</script>", 1)
	cspHash := func(b []byte) string {
		sum := sha256.Sum256(b)
		return "'sha256-" + base64.StdEncoding.EncodeToString(sum[:]) + "'"
	}
	policy := "default-src 'none'; script-src " + cspHash(js) + "; style-src " + cspHash(css) + "; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Content-Security-Policy", policy)
		if r.URL.Path == "/api" && r.Method == "POST" {
			s.api(w, r)
			return
		}
		if r.Method != "GET" && r.Method != "HEAD" {
			w.WriteHeader(405)
			return
		}
		if r.URL.Path != "/" && r.URL.Path != "/index.html" {
			w.WriteHeader(404)
			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Write([]byte(page))
	})
}
func serve(l net.Listener, h http.Handler) {
	server := http.Server{Handler: h, ReadTimeout: 8 * time.Second, WriteTimeout: 40 * time.Second, IdleTimeout: 15 * time.Second, MaxHeaderBytes: 16384}
	server.Serve(l)
}

type service struct {
	sync.Mutex
	url, guest, state, offer string
	key                      cipher.AEAD
	done                     chan struct{}
}

func emit(k, v string) { json.NewEncoder(os.Stdout).Encode(map[string]string{k: v}) }
func (s *service) decode(label, data string, out any) bool {
	a, b, ok := strings.Cut(data, ".")
	iv, e := encoding.DecodeString(a)
	payload, f := encoding.DecodeString(b)
	if !ok || e != nil || f != nil || len(iv) != s.key.NonceSize() {
		return false
	}
	raw, e := s.key.Open(nil, iv, payload, []byte(label))
	return e == nil && json.Unmarshal(raw, out) == nil
}
func (s *service) api(w http.ResponseWriter, r *http.Request) {
	var cmd struct{ Action, Token, Session, Message string }
	if r.Header.Get("Origin") != s.url || r.Header.Get("Content-Type") != "application/json" || json.NewDecoder(http.MaxBytesReader(w, r.Body, 65536)).Decode(&cmd) != nil {
		w.WriteHeader(403)
		return
	}
	s.Lock()
	defer s.Unlock()
	if digest(cmd.Token) != s.guest {
		w.WriteHeader(403)
		return
	}
	result := map[string]string{}
	switch {
	case cmd.Action == "request" && s.state == "waiting" && len(cmd.Session) == 43:
		var guest struct{ Name string }
		if len(cmd.Message) > 1024 || !s.decode("request", cmd.Message, &guest) || guest.Name == "" {
			w.WriteHeader(400)
			return
		}
		s.guest = digest(cmd.Session)
		s.state = "requested"
		emit("request", guest.Name)
	case cmd.Action == "poll":
		result["state"] = s.state
		if s.state == "approved" {
			result["message"] = s.offer
		}
	case cmd.Action == "answer" && s.state == "approved":
		var ans struct{ Type, Sdp string }
		if !s.decode("answer", cmd.Message, &ans) || ans.Type != "answer" || ans.Sdp == "" {
			w.WriteHeader(400)
			return
		}
		s.state = "answered"
		emit("answer", ans.Sdp)
		close(s.done)
	default:
		w.WriteHeader(409)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(result)
}
func run() error {
	input := bufio.NewScanner(os.Stdin)
	if !input.Scan() {
		return errors.New("Open Nakamas.exe")
	}
	offer := append([]byte(nil), input.Bytes()...)
	var initial struct {
		Join, Name string
		Alternate  bool
	}
	if json.Unmarshal(offer, &initial) != nil {
		return errors.New("Invalid startup message")
	}
	if initial.Join != "" {
		return joinLink(initial.Join, initial.Name, input)
	}
	s := &service{state: "waiting", done: make(chan struct{})}
	go func() {
		for input.Scan() {
			s.Lock()
			if input.Text() == "approve" && s.state == "requested" {
				s.state = "approved"
			}
			s.Unlock()
		}
		select {
		case <-s.done:
		case <-time.After(100 * time.Millisecond):
			os.Exit(0)
		}
	}()
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return errors.New("Cannot start local mobile service")
	}
	defer listener.Close()
	addr := listener.Addr().String()
	primary, backup := "Pinggy", "localhost.run"
	if initial.Alternate {
		primary, backup = backup, primary
	}
	tunnel, url, first := openTunnel(addr, !initial.Alternate)
	if first != nil {
		emit("status", primary+" unavailable. Trying "+backup+"…")
		tunnel, url, err = openTunnel(addr, initial.Alternate)
		if err != nil {
			return errors.New(primary + ": " + first.Error() + " | " + backup + ": " + err.Error())
		}
	}
	defer tunnel.Close()
	secret := make([]byte, 32)
	rand.Read(secret)
	block, _ := aes.NewCipher(secret)
	s.key, _ = cipher.NewGCM(block)
	s.offer = s.seal("offer", offer)
	ticket := token()
	s.guest = digest(ticket)
	s.url = url
	link := url + "/#ticket=" + ticket + "&key=" + encoding.EncodeToString(secret)
	png, err := qr.Encode(link, qr.Medium, 330)
	if err != nil {
		return err
	}
	go serve(listener, s.handler())
	json.NewEncoder(os.Stdout).Encode(map[string]string{"url": link, "qr": base64.StdEncoding.EncodeToString(png)})
	lost := make(chan struct{})
	go func() { tunnel.Wait(); close(lost) }()
	select {
	case <-lost:
		return errors.New("Invite tunnel closed. Create a new link.")
	case <-s.done:
		time.Sleep(time.Second)
		return nil
	case <-time.After(10 * time.Minute):
		return errors.New("Invite expired.")
	}
}
func main() {
	if err := run(); err != nil {
		emit("error", err.Error())
	}
}
