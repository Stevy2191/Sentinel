package services

import (
	"context"
	"fmt"

	"gorm.io/gorm"

	"github.com/Stevy2191/Sentinel/backend/internal/cryptutil"
)

// encryptedColumns lists every column that holds cryptutil ciphertext. Add a
// column here whenever a new encrypted field is introduced.
var encryptedColumns = []struct{ table, column string }{
	{"notification_configs", "smtp_password"},
	{"notification_configs", "telegram_bot_token"},
	{"notification_configs", "webhook_url"},
	{"notification_configs", "ntfy_auth_token"},
	{"snmp_credentials", "community"},
	{"snmp_credentials", "auth_password"},
	{"snmp_credentials", "priv_password"},
}

// ReencryptLegacySecrets moves stored secrets that were sealed with the old
// well-known fallback key (installs that never set NOTIFICATION_SECRET_KEY or
// JWT_SECRET) onto the current key. Values the current key already opens are
// left alone, so running it on every start is cheap and safe. It works on
// raw columns, bypassing the model hooks, in one transaction.
func ReencryptLegacySecrets(ctx context.Context, db *gorm.DB) (int, error) {
	moved := 0
	err := db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		for _, c := range encryptedColumns {
			type row struct {
				ID    string
				Value string
			}
			var rows []row
			// Table and column names come from the fixed list above, never input.
			q := fmt.Sprintf(`SELECT id::text AS id, %s AS value FROM %s WHERE %s IS NOT NULL AND %s <> '' FOR UPDATE`,
				c.column, c.table, c.column, c.column)
			if err := tx.Raw(q).Scan(&rows).Error; err != nil {
				return fmt.Errorf("reading %s.%s: %w", c.table, c.column, err)
			}
			for _, r := range rows {
				out, changed, err := cryptutil.Reencrypt(r.Value)
				if err != nil {
					return fmt.Errorf("re-encrypting %s.%s: %w", c.table, c.column, err)
				}
				if !changed {
					continue
				}
				u := fmt.Sprintf(`UPDATE %s SET %s = ? WHERE id = ?::uuid`, c.table, c.column)
				if err := tx.Exec(u, out, r.ID).Error; err != nil {
					return fmt.Errorf("updating %s.%s: %w", c.table, c.column, err)
				}
				moved++
			}
		}
		return nil
	})
	return moved, err
}
