package cryptutil

import (
	"crypto/sha256"
	"errors"
	"testing"
)

// reset clears the configured key so each test starts clean.
func reset(t *testing.T) {
	t.Helper()
	mu.Lock()
	keySet = false
	key = [32]byte{}
	mu.Unlock()
	t.Cleanup(func() {
		mu.Lock()
		keySet = false
		mu.Unlock()
	})
}

func TestNoFallbackKey(t *testing.T) {
	reset(t)
	t.Setenv("NOTIFICATION_SECRET_KEY", "")
	t.Setenv("JWT_SECRET", "")
	if _, err := Encrypt("x"); !errors.Is(err, ErrNoKey) {
		t.Fatalf("Encrypt with no key: err = %v, want ErrNoKey", err)
	}
	if _, err := Decrypt("AAAA"); !errors.Is(err, ErrNoKey) {
		t.Fatalf("Decrypt with no key: err = %v, want ErrNoKey", err)
	}
}

func TestRoundTripConfigured(t *testing.T) {
	reset(t)
	if err := Configure("generated-key"); err != nil {
		t.Fatal(err)
	}
	enc, err := Encrypt("hunter2")
	if err != nil || enc == "" || enc == "hunter2" {
		t.Fatalf("Encrypt: %q %v", enc, err)
	}
	dec, err := Decrypt(enc)
	if err != nil || dec != "hunter2" {
		t.Fatalf("Decrypt: %q %v", dec, err)
	}
	if e, _ := Encrypt(""); e != "" {
		t.Error("empty string should encrypt to empty")
	}
	if Configure("") == nil {
		t.Error("empty key material accepted")
	}
}

func TestEnvOrderKeepsOldInstallsReadable(t *testing.T) {
	reset(t)
	t.Setenv("NOTIFICATION_SECRET_KEY", "")
	t.Setenv("JWT_SECRET", "jwt")
	m, src, ok := KeyFromEnv()
	if !ok || m != "sentinel-notification-secret:jwt" || src == "" {
		t.Fatalf("JWT-derived material = %q %q %v", m, src, ok)
	}
	t.Setenv("NOTIFICATION_SECRET_KEY", "dedicated")
	if m, _, _ := KeyFromEnv(); m != "dedicated" {
		t.Fatalf("NOTIFICATION_SECRET_KEY should win, got %q", m)
	}
	// Lazy resolution from env still works without Configure.
	enc, err := Encrypt("v")
	if err != nil {
		t.Fatal(err)
	}
	if d, err := Decrypt(enc); err != nil || d != "v" {
		t.Fatalf("round trip: %q %v", d, err)
	}
}

func sealLegacy(t *testing.T, plain string) string {
	t.Helper()
	mu.Lock()
	key, keySet = sha256.Sum256([]byte(legacyFallbackPhrase)), true
	mu.Unlock()
	enc, err := Encrypt(plain)
	if err != nil {
		t.Fatal(err)
	}
	return enc
}

func TestReencryptMovesLegacyValues(t *testing.T) {
	reset(t)
	old := sealLegacy(t, "smtp-pass")
	if err := Configure("new-real-key"); err != nil {
		t.Fatal(err)
	}
	if _, err := Decrypt(old); err == nil {
		t.Fatal("new key should not open legacy ciphertext")
	}
	out, changed, err := Reencrypt(old)
	if err != nil || !changed {
		t.Fatalf("Reencrypt legacy: changed=%v err=%v", changed, err)
	}
	if d, err := Decrypt(out); err != nil || d != "smtp-pass" {
		t.Fatalf("after re-encrypt: %q %v", d, err)
	}
	// Idempotent: a second pass changes nothing.
	if again, changed, err := Reencrypt(out); err != nil || changed || again != out {
		t.Fatalf("second pass: changed=%v err=%v", changed, err)
	}
	// Plaintext from before encryption existed is left for the caller.
	if v, changed, err := Reencrypt("https://hooks.example.org/x"); err != nil || changed || v != "https://hooks.example.org/x" {
		t.Fatalf("plaintext: %q %v %v", v, changed, err)
	}
	if v, changed, err := Reencrypt(""); err != nil || changed || v != "" {
		t.Fatalf("empty: %q %v %v", v, changed, err)
	}
}
