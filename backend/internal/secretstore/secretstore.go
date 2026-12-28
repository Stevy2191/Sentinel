// Package secretstore keeps server-generated secrets (the JWT signing secret,
// the at-rest encryption key) in files so they survive a restart without the
// admin having to set them. An explicit environment variable always wins;
// the file is only used when the variable is empty.
//
// Files are written 0600 inside a 0700 directory, atomically (temp file +
// rename), so a crash mid-write can never leave a half-written key behind.
package secretstore

import (
	"crypto/rand"
	"encoding/base64"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// DefaultDir is used when SECRETS_DIR is unset. Docker installs mount a
// named volume here (see docker-compose.yml).
const DefaultDir = "/var/lib/sentinel/secrets"

// Dir returns the configured secrets directory.
func Dir() string {
	if d := strings.TrimSpace(os.Getenv("SECRETS_DIR")); d != "" {
		return d
	}
	return DefaultDir
}

// LoadOrCreate returns the secret stored in dir/name, generating 32 random
// bytes (base64) and saving them if the file does not exist yet. created
// reports whether a new secret was made on this call.
func LoadOrCreate(dir, name string) (value string, created bool, err error) {
	if name == "" || strings.ContainsAny(name, `/\`) || name == "." || name == ".." {
		return "", false, fmt.Errorf("secretstore: invalid secret name %q", name)
	}
	path := filepath.Join(dir, name)
	if b, err := os.ReadFile(path); err == nil {
		v := strings.TrimSpace(string(b))
		if v == "" {
			return "", false, fmt.Errorf("secretstore: %s is empty; delete it to regenerate or put a value in it", path)
		}
		return v, false, nil
	} else if !errors.Is(err, os.ErrNotExist) {
		return "", false, fmt.Errorf("secretstore: reading %s: %w", path, err)
	}

	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", false, fmt.Errorf("secretstore: creating %s: %w", dir, err)
	}
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return "", false, fmt.Errorf("secretstore: generating secret: %w", err)
	}
	v := base64.StdEncoding.EncodeToString(raw)

	tmp, err := os.CreateTemp(dir, "."+name+".tmp-*")
	if err != nil {
		return "", false, fmt.Errorf("secretstore: writing %s: %w", path, err)
	}
	defer os.Remove(tmp.Name()) // no-op after a successful rename
	if err := tmp.Chmod(0o600); err != nil {
		tmp.Close()
		return "", false, fmt.Errorf("secretstore: chmod %s: %w", tmp.Name(), err)
	}
	if _, err := tmp.WriteString(v + "\n"); err != nil {
		tmp.Close()
		return "", false, fmt.Errorf("secretstore: writing %s: %w", path, err)
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return "", false, fmt.Errorf("secretstore: syncing %s: %w", path, err)
	}
	if err := tmp.Close(); err != nil {
		return "", false, fmt.Errorf("secretstore: closing %s: %w", path, err)
	}
	// Link rather than rename: if another process created the file in the
	// meantime, keep theirs so both end up with the same secret.
	if err := os.Link(tmp.Name(), path); err != nil {
		if errors.Is(err, os.ErrExist) {
			v2, _, err2 := LoadOrCreate(dir, name)
			return v2, false, err2
		}
		return "", false, fmt.Errorf("secretstore: saving %s: %w", path, err)
	}
	return v, true, nil
}

// Resolve returns the env var's value when set, otherwise the stored secret
// (created on first use). source says where the value came from, for logs.
func Resolve(envVar, dir, name string) (value, source string, created bool, err error) {
	if v := os.Getenv(envVar); v != "" {
		return v, "environment variable " + envVar, false, nil
	}
	return LoadOrCreateWithSource(dir, name)
}

// LoadOrCreateWithSource is LoadOrCreate plus a description of where the
// value lives, for logs.
func LoadOrCreateWithSource(dir, name string) (value, source string, created bool, err error) {
	v, created, err := LoadOrCreate(dir, name)
	if err != nil {
		return "", "", false, err
	}
	return v, "file " + filepath.Join(dir, name), created, nil
}
