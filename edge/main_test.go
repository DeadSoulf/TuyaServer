package main

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"syscall"
	"testing"
)

func TestQueue(t *testing.T) {
	s := State{Node: "one", Site: "lab"}
	for i := 0; i < 100; i++ {
		s.appendSample(1)
	}
	if len(s.Queue) != 60 || s.Queue[0].Seq != 41 || s.Seq != 100 || s.Dropped != 40 {
		t.Fatal("queue retention")
	}
}
func TestRefuseInvalidDestination(t *testing.T) {
	for _, v := range []string{"http://localhost:1", "https://example.org:443", "https://127.0.0.1:1/report"} {
		if _, err := transport(Config{Node: "n", Site: "s", Endpoint: v}); err == nil {
			t.Fatal(v)
		}
	}
}
func TestStateMismatch(t *testing.T) {
	d := filepath.Join(t.TempDir(), "store")
	if err := initHub(d, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	if err := enroll(d, "node", "site", "https://127.0.0.1:1"); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(d, "nodes/node.json"), filepath.Join(d, "node.json")); err != nil {
		t.Fatal(err)
	}
	f := filepath.Join(d, "state.json")
	if err := writeJSON(f, State{Node: "wrong", Site: "site"}); err != nil {
		t.Fatal(err)
	}
	if err := run(context.Background(), d, true); err == nil || err.Error() != "invalid state or node mismatch" {
		t.Fatal(err)
	}
}

func TestReserveAtBoundaryAndRestart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.json")
	s := State{Node: "n", Site: "s", Seq: 17, Queue: []Report{{Node: "n", Site: "s", Seq: 17}}}
	end, err := s.reserve(path, s.Seq)
	if err != nil || end != 1457 || s.Seq != 17 || len(s.Queue) != 1 {
		t.Fatal("legacy state not preserved", err)
	}
	// No additional filesystem operations are needed inside the lease.
	bad := filepath.Join(path, "impossible")
	for i := 0; i < 1440; i++ {
		if got, err := s.reserve(bad, end); err != nil || got != end {
			t.Fatal("unexpected write", i, err)
		}
		s.Seq++
	}
	if got, err := s.reserve(bad, end); err == nil || got != end {
		t.Fatal("failed reservation granted")
	}
	var restarted State
	data, err := os.ReadFile(path)
	if err != nil || json.Unmarshal(data, &restarted) != nil || restarted.Seq != end || len(restarted.Queue) != 0 {
		t.Fatal("invalid checkpoint", err)
	}
	next, err := restarted.reserve(path, restarted.Seq)
	if err != nil || next != 2897 {
		t.Fatal("next block", err)
	}
	restarted.appendSample(1)
	if restarted.Seq != 1458 {
		t.Fatal("reused sequence")
	}
}

func TestReserveOverflow(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.json")
	s := State{Node: "n", Site: "s", Seq: ^uint64(0) - 1}
	end, err := s.reserve(path, s.Seq)
	if err != nil || end != ^uint64(0) {
		t.Fatal("overflow")
	}
	s.Seq++
	if _, err := s.reserve(path, end); err == nil {
		t.Fatal("exhaustion not detected")
	}
}

func TestExclusiveState(t *testing.T) {
	dir := t.TempDir()
	f, err := os.Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	if err := syscall.Flock(int(f.Fd()), syscall.LOCK_EX); err != nil {
		t.Fatal(err)
	}
	if err := run(context.Background(), dir, false); !errors.Is(err, syscall.EWOULDBLOCK) {
		t.Fatal("expected lock contention", err)
	}
}
