package services

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/pquerna/otp/totp"

	"github.com/Stevy2191/Sentinel/backend/internal/testdb"
)

const testJWTSecret = "test-secret-that-is-long-enough-for-hs256-use"

// A token stops working the moment the account changes: password change,
// role change, "sign out everywhere", deletion. is_admin comes from the row.
func TestDBTokenRevocation(t *testing.T) {
	db := testdb.Open(t)
	ctx := context.Background()
	svc := NewAuthService(db, testJWTSecret)
	user, err := svc.CreateUser(ctx, "revoke_me", "Correct-Horse-Battery-9!", true)
	testdb.Must(t, err)

	tokenFor := func() map[string]interface{} {
		t.Helper()
		u, err := svc.GetUserByID(ctx, user.ID)
		testdb.Must(t, err)
		tok, err := svc.GenerateJWT(u)
		testdb.Must(t, err)
		claims, err := svc.VerifyJWT(tok)
		testdb.Must(t, err)
		return claims
	}

	claims := tokenFor()
	if u, err := svc.UserForToken(ctx, claims); err != nil || !u.IsAdmin {
		t.Fatalf("fresh token: %v admin=%v", err, u != nil && u.IsAdmin)
	}

	// Demotion: the old token is refused rather than carrying admin rights.
	testdb.Must(t, svc.ChangeUserRole(ctx, user.ID, "user"))
	if _, err := svc.UserForToken(ctx, claims); !errors.Is(err, ErrSessionRevoked) {
		t.Fatalf("after demotion: err = %v, want ErrSessionRevoked", err)
	}
	claims = tokenFor()
	if u, err := svc.UserForToken(ctx, claims); err != nil || u.IsAdmin {
		t.Fatalf("new token after demotion: %v admin=%v", err, u != nil && u.IsAdmin)
	}

	testdb.Must(t, svc.ChangePassword(ctx, user.ID, "Correct-Horse-Battery-9!", "Another-Long-Passphrase-7!"))
	if _, err := svc.UserForToken(ctx, claims); !errors.Is(err, ErrSessionRevoked) {
		t.Fatalf("after password change: err = %v", err)
	}

	claims = tokenFor()
	testdb.Must(t, svc.SignOutEverywhere(ctx, user.ID))
	if _, err := svc.UserForToken(ctx, claims); !errors.Is(err, ErrSessionRevoked) {
		t.Fatalf("after sign out everywhere: err = %v", err)
	}

	claims = tokenFor()
	testdb.Must(t, svc.ResetUserPassword(ctx, user.ID, "Admin-Set-Passphrase-42!"))
	if _, err := svc.UserForToken(ctx, claims); !errors.Is(err, ErrSessionRevoked) {
		t.Fatalf("after admin reset: err = %v", err)
	}

	claims = tokenFor()
	testdb.Exec(t, db, `DELETE FROM users WHERE id = ?`, user.ID)
	if _, err := svc.UserForToken(ctx, claims); err == nil {
		t.Fatal("token for a deleted user still accepted")
	}
}

// Tokens issued before token_version existed have no "tv" claim; they stay
// valid (version 0) until they expire, so the upgrade signs nobody out.
func TestDBTokenWithoutVersionClaim(t *testing.T) {
	db := testdb.Open(t)
	ctx := context.Background()
	svc := NewAuthService(db, testJWTSecret)
	id := testdb.NewUser(t, db, false)
	if _, err := svc.UserForToken(ctx, map[string]interface{}{"user_id": id.String()}); err != nil {
		t.Fatalf("legacy token refused: %v", err)
	}
}

func TestDBLoginLockoutIsPerAccount(t *testing.T) {
	db := testdb.Open(t)
	ctx := context.Background()
	svc := NewAuthService(db, testJWTSecret)
	_, err := svc.CreateUser(ctx, "locky", "Correct-Horse-Battery-9!", false)
	testdb.Must(t, err)

	for i := 0; i < maxFailedLogins; i++ {
		if _, err := svc.VerifyPassword(ctx, "locky", "wrong"); err == nil {
			t.Fatal("wrong password accepted")
		}
	}
	_, err = svc.VerifyPassword(ctx, "locky", "Correct-Horse-Battery-9!")
	var locked *AccountLockedError
	if !errors.As(err, &locked) || locked.RetryAfter <= 0 || locked.RetryAfter > loginLockout {
		t.Fatalf("right password during lockout: err = %v, want AccountLockedError", err)
	}

	// Once the lockout passes, the right password works and clears the count.
	testdb.Exec(t, db, `UPDATE users SET login_locked_until = now() - interval '1 second' WHERE username = 'locky'`)
	if _, err := svc.VerifyPassword(ctx, "locky", "Correct-Horse-Battery-9!"); err != nil {
		t.Fatalf("after lockout: %v", err)
	}
	var n int
	testdb.Must(t, db.Raw(`SELECT failed_login_count FROM users WHERE username = 'locky'`).Scan(&n).Error)
	if n != 0 {
		t.Errorf("failed_login_count = %d after success, want 0", n)
	}
}

func TestDBTOTPReplayAndMFALockout(t *testing.T) {
	db := testdb.Open(t)
	ctx := context.Background()
	svc := NewAuthService(db, testJWTSecret)
	user, err := svc.CreateUser(ctx, "mfa_user", "Correct-Horse-Battery-9!", false)
	testdb.Must(t, err)
	secret, _, err := svc.SetupMFA(ctx, user.ID)
	testdb.Must(t, err)

	code, err := totp.GenerateCode(secret, time.Now())
	testdb.Must(t, err)
	testdb.Must(t, svc.ConfirmMFASetup(ctx, user.ID, code))

	// The code used to confirm setup cannot be used again to sign in.
	if ok, err := svc.VerifySecondFactor(ctx, user.ID, code); err != nil || ok {
		t.Fatalf("replayed code: ok=%v err=%v, want refused", ok, err)
	}

	// A code for the next step is fresh and works once.
	next, err := totp.GenerateCode(secret, time.Now().Add(30*time.Second))
	testdb.Must(t, err)
	if ok, err := svc.VerifySecondFactor(ctx, user.ID, next); err != nil || !ok {
		t.Fatalf("fresh code: ok=%v err=%v", ok, err)
	}
	if ok, _ := svc.VerifySecondFactor(ctx, user.ID, next); ok {
		t.Fatal("same code accepted twice")
	}

	// Enough wrong codes lock MFA for the account; even a backup code waits.
	for i := 0; i < maxFailedMFA; i++ {
		_, _ = svc.VerifySecondFactor(ctx, user.ID, "000000")
	}
	u, err := svc.GetUserByID(ctx, user.ID)
	testdb.Must(t, err)
	_, err = svc.VerifySecondFactor(ctx, user.ID, u.MFABackupCodes[0])
	var locked *AccountLockedError
	if !errors.As(err, &locked) {
		t.Fatalf("during MFA lockout: err = %v, want AccountLockedError", err)
	}
}
