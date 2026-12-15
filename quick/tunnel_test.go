package main

import (
	"bufio"
	"crypto/ed25519"
	"crypto/rand"
	"fmt"
	"golang.org/x/crypto/ssh"
	"net"
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestAnnouncements(t *testing.T) {
	for _, url := range []string{"https://rnckk-2405-201-9018-a834-e551-ccf2-398f-130d.run.pinggy-free.link", "https://guest.a.free.pinggy.link", "https://abcdef.lhr.life"} {
		a := &announcement{pinggy: strings.Contains(url, ".pinggy"), url: make(chan string, 1)}
		for _, part := range []string{"See https://admin.localhost.run/ now\n", "\033[32m" + url[:15], url[15:] + "\033[0m\r\n"} {
			a.Write([]byte(part))
		}
		select {
		case got := <-a.url:
			if got != url {
				t.Errorf("got %s expected %s", got, url)
			}
		case <-time.After(100 * time.Millisecond):
			t.Errorf("missing address for %s", url)
		}
	}
}

func TestURLSourceRestrictions(t *testing.T) {
	a := &announcement{url: make(chan string, 1), pinggy: true}
	for _, candidate := range []string{"http://test.run.pinggy-free.link", "https://guest.pinggy.link.example.org", "https://other.lhr.life", "https://dashboard.pinggy.io", "https://guest.pinggy.link@bad.org"} {
		if a.publish(candidate) {
			t.Fatal(candidate)
		}
	}
}
func TestURLAPIOverSSH(t *testing.T) {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	_, key, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	signer, err := ssh.NewSignerFromKey(key)
	if err != nil {
		t.Fatal(err)
	}
	cfg := &ssh.ServerConfig{NoClientAuth: true}
	cfg.AddHostKey(signer)
	done := make(chan error, 1)
	go func() {
		done <- func() error {
			conn, err := ln.Accept()
			if err != nil {
				return err
			}
			defer conn.Close()
			conn.SetDeadline(time.Now().Add(4 * time.Second))
			server, incoming, reqs, err := ssh.NewServerConn(conn, cfg)
			if err != nil {
				return err
			}
			defer server.Close()
			go ssh.DiscardRequests(reqs)
			ch := <-incoming
			if ch == nil || ch.ChannelType() != "direct-tcpip" {
				return fmt.Errorf("missing direct channel")
			}
			var target struct {
				Host   string
				Port   uint32
				Source string
				From   uint32
			}
			if ssh.Unmarshal(ch.ExtraData(), &target) != nil || target.Host != "localhost" || target.Port != 4300 {
				return fmt.Errorf("wrong endpoint")
			}
			stream, requests, err := ch.Accept()
			if err != nil {
				return err
			}
			defer stream.Close()
			go ssh.DiscardRequests(requests)
			req, err := http.ReadRequest(bufio.NewReader(stream))
			if err != nil {
				return err
			}
			if req.URL.Path != "/urls" {
				return fmt.Errorf("wrong path")
			}
			body := `{"urls":["http://demo.run.pinggy-free.link","https://demo.run.pinggy-free.link"]}`
			_, err = fmt.Fprintf(stream, "HTTP/1.1 200 OK\r\nContent-Length: %d\r\nConnection: close\r\n\r\n%s", len(body), body)
			return err
		}()
	}()
	client, err := ssh.Dial("tcp", ln.Addr().String(), &ssh.ClientConfig{User: "fixture", HostKeyCallback: ssh.FixedHostKey(signer.PublicKey())})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	a := &announcement{url: make(chan string, 1), pinggy: true}
	err = pinggyAddress(client, a)
	if e := <-done; e != nil {
		t.Fatal(e)
	}
	if err != nil {
		t.Fatal(err)
	}
	if got := <-a.url; got != "https://demo.run.pinggy-free.link" {
		t.Fatal(got)
	}
}
