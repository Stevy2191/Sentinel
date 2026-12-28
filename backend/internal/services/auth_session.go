package services

import (
	"context"
	"crypto/subtle"
	"errors"
	"fmt"
	"time"

	"github.com/google/uuid"
	"github.com/pquerna/otp"
	"github.com/pquerna/otp/totp"
	"gorm.io/gorm"

	"github.com/Stevy2191/Sentinel/backend/internal/models"
)

// Account-level sign-in limits (#13). They count per account, not per IP, so
// an attacker spreading guesses over many addresses gains nothing. The IP
// limiters in the API layer still apply on top.
const (
	maxFailedLogins = 10
	loginLockout    = 15 * time.Minute
	maxFailedMFA    = 5
	mfaLockout      = 15 * time.Minute
	totpPeriod      = 30
)

// AccountLockedError means the account is temporarily refusing sign-in
// attempts after too many failures.
type AccountLockedError struct{ RetryAfter time.Duration }

func (e *AccountLockedError) Error() string {
	return fmt.Sprintf("too many failed attempts; try again in %s", e.RetryAfter.Round(time.Second))
}

// ErrSessionRevoked is returned for a token whose version no longer matches
// the account (password changed, role changed, signed out everywhere).
var ErrSessionRevoked = errors.New("session has ended; sign in again")

func lockedFor(until *time.Time, now time.Time) (time.Duration, bool) {
	if until == nil || !until.After(now) {
		return 0, false
	}
	return until.Sub(now), true
}

// recordFailure bumps a failure counter and, when it reaches max, locks the
// account and starts the count again. One statement, so concurrent failures
// can't slip past the limit.
func (s *AuthService) recordFailure(ctx context.Context, userID uuid.UUID, countCol, lockCol string, max int, lock time.Duration) {
	q := fmt.Sprintf(`UPDATE users SET
		%[2]s = CASE WHEN %[1]s + 1 >= ? THEN now() + make_interval(secs => ?) ELSE %[2]s END,
		%[1]s = CASE WHEN %[1]s + 1 >= ? THEN 0 ELSE %[1]s + 1 END
		WHERE id = ?`, countCol, lockCol)
	if err := s.db.WithContext(ctx).Exec(q, max, lock.Seconds(), max, userID).Error; err != nil {
		s.logger.Printf("[auth] warning: could not record failed attempt for %s: %v", userID, err)
	}
}

func (s *AuthService) resetFailures(ctx context.Context, userID uuid.UUID, countCol, lockCol string) {
	q := fmt.Sprintf(`UPDATE users SET %s = 0, %s = NULL WHERE id = ? AND (%[1]s <> 0 OR %[2]s IS NOT NULL)`, countCol, lockCol)
	if err := s.db.WithContext(ctx).Exec(q, userID).Error; err != nil {
		s.logger.Printf("[auth] warning: could not reset failed attempts for %s: %v", userID, err)
	}
}

// bumpTokenVersion ends every session the user has.
func bumpTokenVersion(tx *gorm.DB, userID uuid.UUID) error {
	return tx.Exec(`UPDATE users SET token_version = token_version + 1 WHERE id = ?`, userID).Error
}

// SignOutEverywhere ends every session the user has, including the caller's.
func (s *AuthService) SignOutEverywhere(ctx context.Context, userID uuid.UUID) error {
	if err := bumpTokenVersion(s.db.WithContext(ctx), userID); err != nil {
		return fmt.Errorf("signing out everywhere: %w", err)
	}
	s.logger.Printf("[auth] all sessions ended for %s", userID)
	return nil
}

// UserForToken loads the account behind a verified token and checks that
// the token has not been revoked. Callers take is_admin from the returned
// user, never from the token.
func (s *AuthService) UserForToken(ctx context.Context, claims map[string]interface{}) (*models.User, error) {
	idStr, _ := claims["user_id"].(string)
	id, err := uuid.Parse(idStr)
	if err != nil {
		return nil, fmt.Errorf("invalid token subject: %w", err)
	}
	user, err := s.GetUserByID(ctx, id)
	if err != nil {
		return nil, err
	}
	// Tokens from before token_version existed carry no claim: version 0.
	tv, _ := claims["tv"].(float64)
	if int(tv) != user.TokenVersion {
		return nil, ErrSessionRevoked
	}
	return user, nil
}

// totpStep returns the 30-second step a code belongs to, checking one step
// either side of now (the usual clock-skew allowance), or ok=false.
func totpStep(code, secret string, now time.Time) (int64, bool) {
	if len(code) != 6 {
		return 0, false
	}
	base := now.Unix() / totpPeriod
	for _, off := range []int64{0, -1, 1} {
		step := base + off
		want, err := totp.GenerateCodeCustom(secret, time.Unix(step*totpPeriod, 0).UTC(), totp.ValidateOpts{
			Period: totpPeriod, Digits: otp.DigitsSix, Algorithm: otp.AlgorithmSHA1,
		})
		if err != nil {
			return 0, false
		}
		if subtle.ConstantTimeCompare([]byte(want), []byte(code)) == 1 {
			return step, true
		}
	}
	return 0, false
}

// useTOTPOnce accepts a code only if it is valid and its step is newer than
// the last accepted one, recording the step atomically so the same code can
// never be used twice, even by two requests racing each other.
func (s *AuthService) useTOTPOnce(ctx context.Context, user *models.User, code string) (bool, error) {
	step, ok := totpStep(code, user.MFASecret, time.Now())
	if !ok {
		return false, nil
	}
	res := s.db.WithContext(ctx).Exec(
		`UPDATE users SET last_totp_step = ? WHERE id = ? AND last_totp_step < ?`, step, user.ID, step)
	if res.Error != nil {
		return false, fmt.Errorf("recording TOTP use: %w", res.Error)
	}
	if res.RowsAffected == 0 {
		s.logger.Printf("[auth] reused TOTP code refused for %s", user.Username)
		return false, nil
	}
	return true, nil
}

// VerifySecondFactor checks a TOTP code or, failing that, a one-time backup
// code, with the per-account MFA limit applied. A locked account is refused
// before any code is checked.
func (s *AuthService) VerifySecondFactor(ctx context.Context, userID uuid.UUID, code string) (bool, error) {
	user, err := s.GetUserByID(ctx, userID)
	if err != nil {
		return false, err
	}
	if wait, locked := lockedFor(user.MFALockedUntil, time.Now()); locked {
		return false, &AccountLockedError{RetryAfter: wait}
	}
	ok := false
	if user.MFASecret != "" {
		if ok, err = s.useTOTPOnce(ctx, user, code); err != nil {
			return false, err
		}
	}
	if !ok {
		if ok, err = s.VerifyMFABackupCode(ctx, userID, code); err != nil {
			return false, err
		}
	}
	if !ok {
		s.recordFailure(ctx, userID, "failed_mfa_count", "mfa_locked_until", maxFailedMFA, mfaLockout)
		return false, nil
	}
	s.resetFailures(ctx, userID, "failed_mfa_count", "mfa_locked_until")
	return true, nil
}
