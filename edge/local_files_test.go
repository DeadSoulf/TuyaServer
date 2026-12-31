package main

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"syscall"
	"testing"
)

func TestAgentRejectsNonRegularAndOversizedState(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "hub")
	if err := initHub(dir, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	if err := enroll(dir, "node", "site", "https://127.0.0.1:1"); err != nil {
		t.Fatal(err)
	}
	config := filepath.Join(dir, "node.json")
	bundle := filepath.Join(dir, "nodes/node.json")
	ctx, cancel := context.WithCancel(context.Background())
	cancel() // validates files through run without any network or writes
	if err := os.Symlink(bundle, config); err != nil {
		t.Fatal(err)
	}
	if err := run(ctx, dir, false); !errors.Is(err, syscall.ELOOP) {
		t.Fatal("node.json alias accepted", err)
	}
	if err := os.Remove(config); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(bundle, config); err != nil {
		t.Fatal(err)
	}
	if err := run(ctx, dir, false); err != nil {
		t.Fatal("valid config rejected", err)
	}
	state := filepath.Join(dir, "state.json")
	if err := syscall.Mkfifo(state, 0600); err != nil {
		t.Fatal(err)
	}
	if err := run(ctx, dir, false); err == nil {
		t.Fatal("FIFO accepted")
	}
	if err := os.Remove(state); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(state, make([]byte, (256<<10)+1), 0600); err != nil {
		t.Fatal(err)
	}
	if err := run(ctx, dir, false); err == nil {
		t.Fatal("oversized state accepted")
	}
	if err := writeJSON(state, State{Node: "node", Site: "site"}); err != nil {
		t.Fatal(err)
	}
	if err := run(ctx, dir, false); err != nil {
		t.Fatal("valid state rejected", err)
	}
}

func TestHubBoundedRegularRead(t *testing.T) {
	dir := t.TempDir()
	file := filepath.Join(dir, "entry.json")
	if err := os.WriteFile(file, []byte("{}"), 0600); err != nil {
		t.Fatal(err)
	}
	var dst any
	if err := readHubFile(file, &dst); err != nil {
		t.Fatal(err)
	}
	alias := filepath.Join(dir, "alias.json")
	if err := os.Symlink(file, alias); err != nil {
		t.Fatal(err)
	}
	if err := readHubFile(alias, &dst); !errors.Is(err, syscall.ELOOP) {
		t.Fatal("hub accepted alias", err)
	}
	if err := os.Chmod(file, 0644); err != nil {
		t.Fatal(err)
	}
	if err := readHubFile(file, &dst); err == nil {
		t.Fatal("hub accepted public file")
	}
	if _, err := readBoundedRegular(file, 1, false); err == nil {
		t.Fatal("read exceeded bound")
	}
}
