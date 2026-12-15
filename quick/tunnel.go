package main

import (
	"bufio"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"regexp"
	"strings"
	"sync"
	"time"

	"golang.org/x/crypto/ssh"
)

func verifyService(_ string, _ net.Addr, key ssh.PublicKey) error {
	// Published at https://localhost.run/docs/security
	switch ssh.FingerprintSHA256(key) {
	case "SHA256:pG6qrBxubYfWa1Zadu/V0NUgjEDiBds/7e2xzte/QNM", "SHA256:FV8IMJ4IYjYUTnd6on7PqbRjaZf4c1EhhEBgeUdE94I":
		return nil
	}
	return errors.New("unknown service key")
}

var domain = regexp.MustCompile(`^https://[a-z0-9-]+\.(?:(?:[a-z0-9-]+\.)*pinggy(?:-free)?\.(?:link|live|online|website|site)|lhr\.life|lhr\.rocks|localhost\.run|lhr\.domains|lhr\.site)$`)
var ansi = regexp.MustCompile(`\x1b\[[0-9;?]*[a-zA-Z]`)
var linkPattern = regexp.MustCompile(`https://[a-zA-Z0-9.-]+(?:[\s/"'<>]|$)`)

type announcement struct {
	sync.Mutex
	data   string
	url    chan string
	pinggy bool
}

func (a *announcement) publish(candidate string) bool {
	candidate = strings.ToLower(strings.TrimSuffix(candidate, "/"))
	if !domain.MatchString(candidate) || strings.Contains(candidate, ".pinggy") != a.pinggy {
		return false
	}
	switch candidate {
	case "https://admin.localhost.run", "https://www.localhost.run", "https://blog.localhost.run":
		return false
	}
	select {
	case a.url <- candidate:
	default:
	}
	return true
}
func (a *announcement) Write(p []byte) (int, error) {
	a.Lock()
	defer a.Unlock()
	a.data += string(p)
	if len(a.data) > 32768 {
		a.data = a.data[len(a.data)-32768:]
	}
	for _, candidate := range linkPattern.FindAllString(ansi.ReplaceAllString(a.data, ""), -1) {
		if a.publish(strings.TrimRight(candidate, " \r\n\t/\"'<>")) {
			break
		}
	}
	return len(p), nil
}

// Ask the Pinggy debugger directly over the authenticated SSH connection.
// There is no debugger port listening on the user's machine.
func pinggyAddress(client *ssh.Client, info *announcement) error {
	c, err := client.Dial("tcp", "localhost:4300")
	if err != nil {
		return fmt.Errorf("URL channel: %w", err)
	}
	defer c.Close()
	req, _ := http.NewRequest("GET", "http://localhost:4300/urls", nil)
	req.Close = true
	if err = req.Write(c); err != nil {
		return err
	}
	res, err := http.ReadResponse(bufio.NewReader(c), req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return fmt.Errorf("URL API HTTP %d", res.StatusCode)
	}
	var result struct {
		URLs []string `json:"urls"`
	}
	if json.NewDecoder(io.LimitReader(res.Body, 16384)).Decode(&result) != nil {
		return errors.New("invalid URL API response")
	}
	for _, url := range result.URLs {
		if info.publish(url) {
			return nil
		}
	}
	return errors.New("URL API returned no supported HTTPS address")
}
func pollURLs(ctx context.Context, client *ssh.Client, info *announcement, fail chan<- error) {
	for i := 0; i < 5; i++ {
		select {
		case <-ctx.Done():
			return
		case <-time.After(time.Duration(i+1) * 350 * time.Millisecond):
		}
		err := pinggyAddress(client, info)
		if err == nil {
			return
		}
		select {
		case fail <- err:
		default:
		}
	}
}

func forward(ch ssh.NewChannel, target string) {
	conn, err := net.DialTimeout("tcp", target, 3*time.Second)
	if err != nil {
		ch.Reject(ssh.ConnectionFailed, "Unavailable")
		return
	}
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(45 * time.Second))
	stream, requests, err := ch.Accept()
	if err != nil {
		return
	}
	defer stream.Close()
	go ssh.DiscardRequests(requests)
	go func() { io.Copy(conn, stream); conn.(*net.TCPConn).CloseWrite() }()
	io.Copy(stream, conn)
}

func openTunnel(target string, pinggy bool) (*ssh.Client, string, error) {
	address := "localhost.run:22"
	port := uint32(80)
	config := &ssh.ClientConfig{User: "nokey", HostKeyCallback: verifyService}
	if pinggy {
		address = "free.pinggy.io:443"
		port = 0
		config.User = "anonymous"
		_, private, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			return nil, "", err
		}
		signer, err := ssh.NewSignerFromKey(private)
		if err != nil {
			return nil, "", err
		}
		config.Auth = []ssh.AuthMethod{ssh.PublicKeys(signer), ssh.Password("")}
		config.HostKeyAlgorithms = []string{ssh.KeyAlgoRSASHA512, ssh.KeyAlgoRSASHA256}
		config.HostKeyCallback = func(_ string, _ net.Addr, key ssh.PublicKey) error {
			if ssh.FingerprintSHA256(key) != "SHA256:nFd5rfJMGuZXvfeRzJ/BtT3TfksAxTWMajcrHRcI7AM" {
				return errors.New("unexpected Pinggy key")
			}
			return nil
		}
	}
	raw, err := net.DialTimeout("tcp", address, 7*time.Second)
	if err != nil {
		return nil, "", err
	}
	raw.SetDeadline(time.Now().Add(18 * time.Second))
	success := false
	defer func() {
		if !success {
			raw.Close()
		}
	}()

	info := &announcement{url: make(chan string, 1), pinggy: pinggy}
	config.BannerCallback = func(msg string) error { info.Write([]byte(msg)); return nil }
	c, channels, reqs, err := ssh.NewClientConn(raw, address, config)
	if err != nil {
		return nil, "", fmt.Errorf("SSH handshake: %w", err)
	}
	client := ssh.NewClient(c, channels, reqs)
	incoming := client.HandleChannelOpen("forwarded-tcpip")
	go func() {
		for ch := range incoming {
			go forward(ch, target)
		}
	}()
	ok, _, err := client.SendRequest("tcpip-forward", true, ssh.Marshal(struct {
		Address string
		Port    uint32
	}{"localhost", port}))
	if err != nil {
		return nil, "", fmt.Errorf("forward request: %w", err)
	}
	if !ok {
		return nil, "", errors.New("tunnel unavailable")
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	failures := make(chan error, 5)
	if pinggy {
		go pollURLs(ctx, client, info, failures)
	}
	session, err := client.NewSession()
	if err != nil {
		return nil, "", fmt.Errorf("SSH session: %w", err)
	}
	session.Stdout = info
	session.Stderr = info
	if err = session.Shell(); err != nil {
		return nil, "", fmt.Errorf("SSH shell: %w", err)
	}
	disconnected := make(chan error, 1)
	go func() { disconnected <- client.Wait() }()
	timeout := time.NewTimer(12 * time.Second)
	defer timeout.Stop()
	last := errors.New("no HTTPS address in SSH output")
	for {
		select {
		case url := <-info.url:
			raw.SetDeadline(time.Time{})
			success = true
			return client, url, nil
		case last = <-failures:
		case err := <-disconnected:
			return nil, "", fmt.Errorf("connection closed before URL: %v", err)
		case <-timeout.C:
			return nil, "", fmt.Errorf("address timeout: %w", last)
		}
	}
}
