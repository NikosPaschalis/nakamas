package main

import (
	"net/http/httptest"
	"testing"
)

func TestNativeInvite(t *testing.T) {
	ticket, key := token(), token()
	suffix := "/#ticket=" + ticket + "&key=" + key
	for _, host := range []string{"http://test.lhr.life", "https://user@test.lhr.life", "https://test.lhr.life.evil.test", "https://localhost", "https://test.lhr.life:444"} {
		if _, _, err := parseInvite(host + suffix); err == nil {
			t.Fatal("accepted", host)
		}
	}
	link := "https://test-0.run.pinggy-free.link" + suffix
	for _, bad := range []string{link + "&key=" + key, link[:len(link)-1], link + "&ticket=" + ticket} {
		if _, _, err := parseInvite(bad); err == nil {
			t.Fatal("invalid secret accepted")
		}
	}
	s, id, err := parseInvite(link)
	if err != nil || id != ticket {
		t.Fatal("valid link rejected")
	}
	s.guest = digest(ticket)
	s.done = make(chan struct{})
	s.state = "waiting"
	s.offer = s.seal("offer", []byte(`{"name":"Host"}`))
	srv := httptest.NewTLSServer(s.handler())
	defer srv.Close()
	client, _, _ := parseInvite(link)
	client.url = srv.URL
	s.url = srv.URL
	g := joinClient{service: client, token: ticket, client: srv.Client()}
	sess := token()
	if _, err = g.send("request", sess, client.seal("request", []byte(`{"name":"Guest"}`))); err != nil {
		t.Fatal(err)
	}
	if _, err = g.send("poll", "", ""); err == nil {
		t.Fatal("ticket replayed")
	}
	g.token = sess
	if r, e := g.send("poll", "", ""); e != nil || r.Message != "" || r.State != "requested" {
		t.Fatal("preapproval")
	}
	s.Lock()
	s.state = "approved"
	s.Unlock()
	var data struct{ Name string }
	if r, e := g.send("poll", "", ""); e != nil || !client.decode("offer", r.Message, &data) || data.Name != "Host" || client.decode("answer", r.Message, &data) {
		t.Fatal("offer authentication")
	}
	msg := client.seal("answer", []byte(`{"type":"answer","sdp":"test"}`))
	if _, err = g.send("answer", "", msg); err != nil {
		t.Fatal(err)
	}
	if _, err = g.send("answer", "", msg); err == nil {
		t.Fatal("answer replayed")
	}
}
