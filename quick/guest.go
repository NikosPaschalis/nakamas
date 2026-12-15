package main

import (
	"bufio"
	"bytes"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"
)

// The invite secret stays local. Only the single-use ticket and sealed
// signaling messages are sent to the HTTPS origin.
func parseInvite(link string) (*service, string, error) {
	bad := errors.New("Paste the full Nakamas link, including the part after #.")
	u, err := url.Parse(strings.TrimSpace(link))
	if err != nil || u.Scheme != "https" || u.User != nil || u.Path != "/" || u.RawQuery != "" || !domain.MatchString("https://"+u.Host) {
		return nil, "", bad
	}
	fields, err := url.ParseQuery(u.Fragment)
	if err != nil || len(fields) != 2 || len(fields["ticket"]) != 1 || len(fields["key"]) != 1 {
		return nil, "", bad
	}
	ticket := fields.Get("ticket")
	id, e := encoding.Strict().DecodeString(ticket)
	key, f := encoding.Strict().DecodeString(fields.Get("key"))
	if e != nil || f != nil || len(id) != 32 || len(key) != 32 {
		return nil, "", bad
	}
	block, err := aes.NewCipher(key)
	if err != nil {
		return nil, "", bad
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		return nil, "", bad
	}
	return &service{url: "https://" + u.Host, key: aead}, ticket, nil
}

func (s *service) seal(label string, data []byte) string {
	nonce := make([]byte, s.key.NonceSize())
	rand.Read(nonce)
	encrypted := s.key.Seal(nil, nonce, data, []byte(label))
	return encoding.EncodeToString(nonce) + "." + encoding.EncodeToString(encrypted)
}

type reply struct{ State, Message string }
type joinClient struct {
	service *service
	client  *http.Client
	token   string
}

func (g *joinClient) send(action, session, message string) (reply, error) {
	var response reply
	body, _ := json.Marshal(map[string]string{"action": action, "token": g.token, "session": session, "message": message})
	req, err := http.NewRequest(http.MethodPost, g.service.url+"/api", bytes.NewReader(body))
	if err != nil {
		return response, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", g.service.url)
	req.Header.Set("User-Agent", "Nakamas-Desktop/9")
	if strings.Contains(req.URL.Hostname(), ".pinggy") {
		req.Header.Set("X-Pinggy-No-Screen", "1")
	}
	res, err := g.client.Do(req)
	if err != nil {
		return response, errors.New("Cannot reach the invite service. Ask the host for a new link.")
	}
	defer res.Body.Close()
	if res.StatusCode == 403 || res.StatusCode == 409 {
		return response, errors.New("Invite expired, already used or revoked.")
	}
	if res.StatusCode != 200 {
		return response, fmt.Errorf("Invite service returned HTTP %d. Check that the host is online.", res.StatusCode)
	}
	if json.NewDecoder(io.LimitReader(res.Body, 65536)).Decode(&response) != nil {
		return response, errors.New("The invite page did not return a Nakamas response.")
	}
	return response, nil
}
func (g *joinClient) join(name string, input *bufio.Scanner) error {
	session := token()
	request, _ := json.Marshal(map[string]string{"name": name})
	if _, err := g.send("request", session, g.service.seal("request", request)); err != nil {
		return err
	}
	g.token = session
	answers := make(chan string, 1)
	go func() {
		defer close(answers)
		if input.Scan() {
			answers <- input.Text()
		}
	}()
	emit("status", "Waiting for host approval…")
	deadline := time.Now().Add(10 * time.Minute)
	for time.Now().Before(deadline) {
		select {
		case <-answers:
			return nil
		case <-time.After(time.Second):
		}
		r, err := g.send("poll", "", "")
		if err != nil {
			return err
		}
		if r.State == "requested" {
			continue
		}
		var data struct{ SDP struct{ Type, SDP string } }
		if r.State != "approved" || !g.service.decode("offer", r.Message, &data) || data.SDP.Type != "offer" || len(data.SDP.SDP) > 32768 {
			return errors.New("Could not verify the host offer.")
		}
		emit("offer", data.SDP.SDP)
		select {
		case answer, ok := <-answers:
			if !ok {
				return nil
			}
			var sdp string
			if json.Unmarshal([]byte(answer), &sdp) != nil || sdp == "" {
				return errors.New("Invalid local answer")
			}
			payload, _ := json.Marshal(map[string]string{"type": "answer", "sdp": sdp})
			if _, err = g.send("answer", "", g.service.seal("answer", payload)); err != nil {
				return err
			}
			emit("joined", "ok")
			return nil
		case <-time.After(22 * time.Second):
			return errors.New("Local WebRTC setup timed out.")
		}
	}
	return errors.New("Invite expired.")
}
func joinLink(link, name string, input *bufio.Scanner) error {
	s, ticket, err := parseInvite(link)
	if err != nil {
		return err
	}
	client := &http.Client{Timeout: 10 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	guest := joinClient{service: s, token: ticket, client: client}
	return guest.join(name, input)
}
