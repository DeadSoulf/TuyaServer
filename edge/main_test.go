package main

import (
	"context"
	"os"
	"path/filepath"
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
