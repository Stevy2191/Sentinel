package main

import (
	"context"
	"fmt"
	"log"

	"gorm.io/gorm"

	"github.com/Stevy2191/Sentinel/backend/internal/cryptutil"
	"github.com/Stevy2191/Sentinel/backend/internal/secretstore"
	"github.com/Stevy2191/Sentinel/backend/internal/services"
)

// setupSecrets resolves the JWT signing secret and the at-rest encryption
// key, then moves any secrets still sealed with the old built-in key onto the
// real one. Explicit env vars always win. When one is unset, a random value
// is generated on first start and stored in SECRETS_DIR, so sessions and
// stored credentials survive restarts. There is no built-in fallback key:
// if a secret can be neither read nor stored, the server refuses to start.
func setupSecrets(ctx context.Context, db *gorm.DB) (string, error) {
	dir := secretstore.Dir()

	jwt, src, created, err := secretstore.Resolve("JWT_SECRET", dir, "jwt.secret")
	if err != nil {
		return "", fmt.Errorf("JWT secret: %w (set JWT_SECRET, or make SECRETS_DIR=%s writable)", err, dir)
	}
	logSecret("JWT signing secret", src, created)

	material, src, ok := cryptutil.KeyFromEnv()
	if !ok {
		material, src, created, err = secretstore.LoadOrCreateWithSource(dir, "encryption.key")
		if err != nil {
			return "", fmt.Errorf("encryption key: %w (set NOTIFICATION_SECRET_KEY, or make SECRETS_DIR=%s writable)", err, dir)
		}
		logSecret("encryption key", src, created)
	} else {
		logSecret("encryption key", src, false)
	}
	if err := cryptutil.Configure(material); err != nil {
		return "", err
	}

	n, err := services.ReencryptLegacySecrets(ctx, db)
	if err != nil {
		return "", fmt.Errorf("moving stored secrets off the old default key: %w", err)
	}
	if n > 0 {
		log.Printf("re-encrypted %d stored secret(s) that used the old built-in default key", n)
	}
	return jwt, nil
}

func logSecret(what, src string, created bool) {
	if created {
		log.Printf("%s: none was set, so a new one was generated and saved to %s. Back up that file with your database backups.", what, src)
		return
	}
	log.Printf("%s: using %s", what, src)
}
