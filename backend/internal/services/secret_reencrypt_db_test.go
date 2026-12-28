package services

import (
	"context"
	"testing"

	"github.com/Stevy2191/Sentinel/backend/internal/cryptutil"
	"github.com/Stevy2191/Sentinel/backend/internal/models"
	"github.com/Stevy2191/Sentinel/backend/internal/testdb"
)

// Installs that never set a key stored secrets under the old built-in key.
// The startup pass must move them to the real key, leave current ciphertext
// and pre-encryption plaintext alone, and be safe to run again.
func TestDBReencryptLegacySecrets(t *testing.T) {
	db := testdb.Open(t)
	ctx := context.Background()

	legacy, err := cryptutil.SealWith(cryptutil.LegacyKeyMaterial, "smtp-pass")
	testdb.Must(t, err)
	current, err := cryptutil.Encrypt("tg-token")
	testdb.Must(t, err)
	legacyCommunity, err := cryptutil.SealWith(cryptutil.LegacyKeyMaterial, "c0mmunity")
	testdb.Must(t, err)

	testdb.Exec(t, db, `INSERT INTO notification_configs (channel, name, smtp_password, telegram_bot_token, webhook_url)
		VALUES ('email', 'mail', ?, ?, 'https://hooks.example.org/plain')`, legacy, current)
	testdb.Exec(t, db, `INSERT INTO snmp_credentials (name, version, community) VALUES ('v2', '2c', ?)`, legacyCommunity)

	n, err := ReencryptLegacySecrets(ctx, db)
	testdb.Must(t, err)
	if n != 2 {
		t.Fatalf("moved %d values, want 2", n)
	}

	var row struct{ SMTPPassword, TelegramBotToken, WebhookURL string }
	testdb.Must(t, db.Raw(`SELECT smtp_password, telegram_bot_token, webhook_url FROM notification_configs`).Scan(&row).Error)
	if row.SMTPPassword == legacy {
		t.Error("legacy smtp_password not rewritten")
	}
	if p, err := cryptutil.Decrypt(row.SMTPPassword); err != nil || p != "smtp-pass" {
		t.Errorf("smtp_password after pass = %q, %v", p, err)
	}
	if row.TelegramBotToken != current {
		t.Error("value already under the current key was rewritten")
	}
	if row.WebhookURL != "https://hooks.example.org/plain" {
		t.Error("pre-encryption plaintext was touched")
	}

	var cred models.SNMPCredential
	testdb.Must(t, db.Raw(`SELECT * FROM snmp_credentials`).Scan(&cred).Error)
	if c, err := cryptutil.Decrypt(cred.Community); err != nil || c != "c0mmunity" {
		t.Errorf("community after pass = %q, %v", c, err)
	}

	again, err := ReencryptLegacySecrets(ctx, db)
	testdb.Must(t, err)
	if again != 0 {
		t.Errorf("second pass moved %d values, want 0", again)
	}
}
