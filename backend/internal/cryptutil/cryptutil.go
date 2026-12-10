// Package cryptutil provides at-rest encryption for sensitive config values
// (SMTP passwords, bot tokens, webhook URLs) stored in Postgres. It uses
// AES-256-GCM with a key from configuration (NOTIFICATION_SECRET_KEY, or a key
// the server generates and stores on first start). There is no built-in key.
package cryptutil

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"log"
	"os"
	"sync"
)

// legacyFallbackPhrase is the well-known key older releases fell back to
// when neither NOTIFICATION_SECRET_KEY nor JWT_SECRET was set. It is never
// used to encrypt anymore; it is only tried when re-encrypting old rows
// (see Reencrypt) so those installs can move to a real key.
const legacyFallbackPhrase = "sentinel-insecure-default-notification-key"

// ErrNoKey is returned when no encryption key has been configured. There is
// deliberately no built-in fallback key.
var ErrNoKey = errors.New("cryptutil: no encryption key configured (set NOTIFICATION_SECRET_KEY or let the server generate one)")

var (
	mu     sync.RWMutex
	key    [32]byte
	keySet bool
)

// Configure sets the key from explicit key material, e.g. a secret the
// server generated and stored on first start. Called once at startup.
func Configure(material string) error {
	if material == "" {
		return errors.New("cryptutil: empty key material")
	}
	mu.Lock()
	defer mu.Unlock()
	key = sha256.Sum256([]byte(material))
	keySet = true
	return nil
}

// KeyFromEnv returns key material from the environment, in order:
//  1. NOTIFICATION_SECRET_KEY - dedicated key material, recommended.
//  2. JWT_SECRET - derived, kept so existing installs that only set
//     JWT_SECRET can still read what they stored.
//
// ok is false when neither is set; the caller then supplies a generated key
// through Configure.
func KeyFromEnv() (material string, source string, ok bool) {
	if k := os.Getenv("NOTIFICATION_SECRET_KEY"); k != "" {
		return k, "NOTIFICATION_SECRET_KEY", true
	}
	if j := os.Getenv("JWT_SECRET"); j != "" {
		return "sentinel-notification-secret:" + j, "derived from JWT_SECRET", true
	}
	return "", "", false
}

// currentKey returns the configured key, falling back to the environment so
// tools and tests that never call Configure keep working. It never falls
// back to a built-in key.
func currentKey() ([32]byte, error) {
	mu.RLock()
	if keySet {
		k := key
		mu.RUnlock()
		return k, nil
	}
	mu.RUnlock()
	material, source, ok := KeyFromEnv()
	if !ok {
		return [32]byte{}, ErrNoKey
	}
	if source != "NOTIFICATION_SECRET_KEY" {
		log.Printf("[cryptutil] NOTIFICATION_SECRET_KEY is not set; deriving the " +
			"encryption key from JWT_SECRET. Set a dedicated NOTIFICATION_SECRET_KEY " +
			"for independent key material.")
	}
	if err := Configure(material); err != nil {
		return [32]byte{}, err
	}
	return sha256.Sum256([]byte(material)), nil
}

func gcmFor(k [32]byte) (cipher.AEAD, error) {
	block, err := aes.NewCipher(k[:])
	if err != nil {
		return nil, err
	}
	return cipher.NewGCM(block)
}

func newGCM() (cipher.AEAD, error) {
	k, err := currentKey()
	if err != nil {
		return nil, err
	}
	return gcmFor(k)
}

// Encrypt returns a base64-encoded, AES-256-GCM-sealed form of plaintext.
// An empty string encrypts to an empty string, so "not set" round-trips
// cleanly without callers needing to special-case it.
func Encrypt(plaintext string) (string, error) {
	if plaintext == "" {
		return "", nil
	}
	g, err := newGCM()
	if err != nil {
		return "", fmt.Errorf("cryptutil: building cipher: %w", err)
	}
	nonce := make([]byte, g.NonceSize())
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		return "", fmt.Errorf("cryptutil: generating nonce: %w", err)
	}
	sealed := g.Seal(nonce, nonce, []byte(plaintext), nil)
	return base64.StdEncoding.EncodeToString(sealed), nil
}

// Decrypt reverses Encrypt. An empty string decrypts to an empty string.
func Decrypt(ciphertext string) (string, error) {
	if ciphertext == "" {
		return "", nil
	}
	g, err := newGCM()
	if err != nil {
		return "", fmt.Errorf("cryptutil: building cipher: %w", err)
	}
	return openWith(g, ciphertext)
}

func openWith(g cipher.AEAD, ciphertext string) (string, error) {
	raw, err := base64.StdEncoding.DecodeString(ciphertext)
	if err != nil {
		return "", fmt.Errorf("cryptutil: invalid ciphertext encoding: %w", err)
	}
	if len(raw) < g.NonceSize() {
		return "", errors.New("cryptutil: ciphertext too short")
	}
	nonce, sealed := raw[:g.NonceSize()], raw[g.NonceSize():]
	plain, err := g.Open(nil, nonce, sealed, nil)
	if err != nil {
		return "", fmt.Errorf("cryptutil: decryption failed (wrong key or not ciphertext): %w", err)
	}
	return string(plain), nil
}

// Reencrypt moves one stored value off the old well-known fallback key.
// It returns the value unchanged when the current key already opens it (or
// it is empty or not ciphertext at all), and a fresh ciphertext under the
// current key when only the legacy key opens it.
func Reencrypt(stored string) (out string, changed bool, err error) {
	if stored == "" {
		return stored, false, nil
	}
	if _, err := Decrypt(stored); err == nil {
		return stored, false, nil
	} else if errors.Is(err, ErrNoKey) {
		return stored, false, err
	}
	legacy, err := gcmFor(sha256.Sum256([]byte(legacyFallbackPhrase)))
	if err != nil {
		return stored, false, err
	}
	plain, err := openWith(legacy, stored)
	if err != nil {
		// Neither key opens it: plaintext from before encryption existed, or
		// data from another key. Leave it for the caller's existing handling.
		return stored, false, nil
	}
	enc, err := Encrypt(plain)
	if err != nil {
		return stored, false, err
	}
	return enc, true, nil
}

// LegacyKeyMaterial is the old built-in key phrase. Exported only so tests in
// other packages can build legacy rows with SealWith; never encrypt with it.
const LegacyKeyMaterial = legacyFallbackPhrase

// SealWith encrypts plaintext under the given key material without touching
// the configured key. Tests use it to fabricate rows from older releases.
func SealWith(material, plaintext string) (string, error) {
	g, err := gcmFor(sha256.Sum256([]byte(material)))
	if err != nil {
		return "", err
	}
	nonce := make([]byte, g.NonceSize())
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(g.Seal(nonce, nonce, []byte(plaintext), nil)), nil
}

// Configured reports whether a key is available (configured or from env).
func Configured() bool {
	_, err := currentKey()
	return err == nil
}
