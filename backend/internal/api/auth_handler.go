package api

import (
	"context"
	"errors"
	"log"
	"net/http"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"

	"github.com/Stevy2191/Sentinel/backend/internal/models"
	"github.com/Stevy2191/Sentinel/backend/internal/services"
)

// respondAuthError writes the nested auth error envelope.
func respondAuthError(c *gin.Context, code int, message string) {
	// Aborts, not just writes. Gin runs the next handler in the chain whenever
	// a middleware returns without aborting, so a middleware that only wrote a
	// 401 or 403 still let the handler it was guarding run: the caller saw the
	// refusal while the action went ahead anyway.
	c.AbortWithStatusJSON(code, gin.H{
		"success": false,
		"error":   gin.H{"code": code, "message": message},
	})
}

const authCookieName = "sentinel_token"

// isRequestSecure reports whether the inbound request arrived over TLS,
// either directly or via a reverse proxy that set X-Forwarded-Proto (as
// nginx.conf does). Used to decide the cookie's Secure flag dynamically,
// since the default docker-compose deployment serves plain HTTP.
func isRequestSecure(c *gin.Context) bool {
	if c.Request.TLS != nil {
		return true
	}
	return strings.EqualFold(c.GetHeader("X-Forwarded-Proto"), "https")
}

// setAuthCookie issues the httpOnly JWT cookie used by the SPA. maxAge is in
// seconds; pass authService.jwtExpiry-equivalent from the caller.
func setAuthCookie(c *gin.Context, token string, maxAge int) {
	c.SetSameSite(http.SameSiteLaxMode)
	c.SetCookie(authCookieName, token, maxAge, "/api", "", isRequestSecure(c), true)
}

// clearAuthCookie removes the auth cookie (logout).
func clearAuthCookie(c *gin.Context) {
	c.SetSameSite(http.SameSiteLaxMode)
	c.SetCookie(authCookieName, "", -1, "/api", "", isRequestSecure(c), true)
}

// ---- Request bodies ----

type registerRequest struct {
	Username        string `json:"username"`
	Password        string `json:"password"`
	PasswordConfirm string `json:"password_confirm"`
}

type loginRequest struct {
	Username string `json:"username"`
	Password string `json:"password"`
}

type verifyMFARequest struct {
	MFAToken string `json:"mfa_token"`
	TOTPCode string `json:"totp_code"`
}

type totpRequest struct {
	TOTPCode string `json:"totp_code"`
}

type changePasswordRequest struct {
	CurrentPassword string `json:"current_password"`
	NewPassword     string `json:"new_password"`
}

// RegisterHandler handles POST /api/v1/auth/register. The first account created
// becomes an admin. Registration must be enabled (see the settings service),
// except for that very first account, which is always allowed so a fresh
// install can bootstrap its admin even when registration defaults to closed.
func RegisterHandler(authService *services.AuthService, settingsService *services.SettingsService) gin.HandlerFunc {
	return func(c *gin.Context) {
		var req registerRequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}

		if allowed, retryAfter := registerLimiter.Allowed(c.ClientIP()); !allowed {
			respondRateLimited(c, retryAfter)
			return
		}

		if req.Username == "" || req.Password == "" {
			respondAuthError(c, http.StatusBadRequest, "username and password are required")
			return
		}
		if req.Password != req.PasswordConfirm {
			respondAuthError(c, http.StatusBadRequest, "passwords do not match")
			return
		}

		ctx := c.Request.Context()
		hasUsers, err := authService.HasAnyUser(ctx)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, err.Error())
			return
		}
		// Block self-registration when it's disabled — but always allow the first
		// account so the instance can bootstrap its admin.
		if hasUsers && !settingsService.RegistrationEnabled(ctx) {
			registerLimiter.RecordFailure(c.ClientIP())
			respondAuthError(c, http.StatusForbidden, "User registration is currently disabled")
			return
		}
		isAdmin := !hasUsers

		user, err := authService.CreateUser(ctx, req.Username, req.Password, isAdmin)
		if err != nil {
			registerLimiter.RecordFailure(c.ClientIP())
			respondAuthError(c, http.StatusBadRequest, err.Error())
			return
		}

		log.Printf("User registered: %s (admin=%t)", user.Username, isAdmin)
		respondSuccess(c, http.StatusCreated, gin.H{
			"user_id":  user.ID,
			"username": user.Username,
			"is_admin": user.IsAdmin,
			"message":  "User created successfully",
		})
	}
}

// AuthStatusHandler handles GET /api/v1/auth/status (public). It exposes the
// bits a login page needs before authenticating: whether self-registration is
// open, whether initial setup is still required (no accounts exist yet), and
// the instance's display name. The UI shows the sign-up link when registration
// is open OR setup is required, so the very first admin can always be created
// even with registration closed.
//
// app_name is public on purpose: it is branding meant to be read on the
// sign-in screen, before anyone has credentials. default_check_interval rides
// along because the monitor-create form needs it and any authenticated user may
// create a monitor, while /settings is admin-only; it is a UI default, not a
// secret.
func AuthStatusHandler(authService *services.AuthService, settingsService *services.SettingsService) gin.HandlerFunc {
	return func(c *gin.Context) {
		ctx := c.Request.Context()
		hasUsers, err := authService.HasAnyUser(ctx)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, err.Error())
			return
		}
		respondSuccess(c, http.StatusOK, gin.H{
			"registration_enabled":   settingsService.RegistrationEnabled(ctx),
			"setup_required":         !hasUsers,
			"app_name":               settingsService.AppName(ctx),
			"default_check_interval": settingsService.DefaultCheckInterval(ctx, models.DefaultMonitorCheckInterval),
			// Readable by everyone, changeable only by an admin via /settings:
			// the UI formats timestamps with it so the screen and a rendered
			// report agree, and it is a display convention, not a secret.
			"report_timezone": settingsService.ReportTimezone(ctx),
			// Same reasoning as default_check_interval above: the monitor-create
			// form shows this in its SLA Target helper text, and it is a UI
			// default, not a secret.
			"default_sla_target": settingsService.DefaultSLATarget(ctx),
		})
	}
}

// LoginHandler handles POST /api/v1/auth/login.
func LoginHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		var req loginRequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}
		log.Printf("User login attempt: %s", req.Username)

		ip := c.ClientIP()
		userKey := ip + ":" + strings.ToLower(req.Username)

		if allowed, retryAfter := loginIPLimiter.Allowed(ip); !allowed {
			respondRateLimited(c, retryAfter)
			return
		}
		if allowed, retryAfter := loginUserLimiter.Allowed(userKey); !allowed {
			respondRateLimited(c, retryAfter)
			return
		}

		ctx := c.Request.Context()
		user, err := authService.VerifyPassword(ctx, req.Username, req.Password)
		var locked *services.AccountLockedError
		if errors.As(err, &locked) {
			respondRateLimited(c, locked.RetryAfter)
			return
		}
		if err != nil {
			loginIPLimiter.RecordFailure(ip)
			loginUserLimiter.RecordFailure(userKey)
			respondAuthError(c, http.StatusUnauthorized, "Invalid credentials")
			return
		}
		loginIPLimiter.RecordSuccess(ip)
		loginUserLimiter.RecordSuccess(userKey)

		if user.MFAEnabled {
			mfaToken, err := authService.GenerateMFAToken(user.ID, user.Username)
			if err != nil {
				respondAuthError(c, http.StatusInternalServerError, "could not start MFA challenge")
				return
			}
			respondSuccess(c, http.StatusOK, gin.H{
				"mfa_required": true,
				"mfa_token":    mfaToken,
			})
			return
		}

		token, err := authService.GenerateJWT(user)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, "could not issue token")
			return
		}
		setAuthCookie(c, token, int(authService.JWTExpiry().Seconds()))
		respondSuccess(c, http.StatusOK, gin.H{
			"user_id":     user.ID,
			"username":    user.Username,
			"is_admin":    user.IsAdmin,
			"mfa_enabled": false,
		})
	}
}

// VerifyMFAHandler handles POST /api/v1/auth/mfa/verify. It accepts either a
// TOTP code or a backup code.
func VerifyMFAHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		var req verifyMFARequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}

		ctx := c.Request.Context()
		userID, username, err := authService.VerifyMFAToken(req.MFAToken)
		if err != nil {
			respondAuthError(c, http.StatusUnauthorized, "MFA session expired")
			return
		}

		mfaKey := c.ClientIP() + ":" + userID.String()
		if allowed, retryAfter := mfaLimiter.Allowed(mfaKey); !allowed {
			respondRateLimited(c, retryAfter)
			return
		}

		// TOTP (each code once) or a one-time backup code, with the
		// per-account limit applied whatever IP the guesses come from.
		ok, err := authService.VerifySecondFactor(ctx, userID, req.TOTPCode)
		var locked *services.AccountLockedError
		if errors.As(err, &locked) {
			respondRateLimited(c, locked.RetryAfter)
			return
		}
		if !ok {
			mfaLimiter.RecordFailure(mfaKey)
			respondAuthError(c, http.StatusUnauthorized, "Invalid TOTP code or backup code")
			return
		}
		mfaLimiter.RecordSuccess(mfaKey)

		user, err := authService.GetUserByID(ctx, userID)
		if err != nil {
			respondAuthError(c, http.StatusUnauthorized, "user not found")
			return
		}
		token, err := authService.GenerateJWT(user)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, "could not issue token")
			return
		}
		setAuthCookie(c, token, int(authService.JWTExpiry().Seconds()))
		respondSuccess(c, http.StatusOK, gin.H{
			"user_id":  userID,
			"username": username,
		})
	}
}

// SetupMFAHandler handles POST /api/v1/auth/mfa/setup (protected).
func SetupMFAHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		ctx := c.Request.Context()

		secret, qrURL, err := authService.SetupMFA(ctx, userID)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, err.Error())
			return
		}
		// Backup codes are generated during setup; return them once for the user
		// to record.
		user, err := authService.GetUserByID(ctx, userID)
		if err != nil {
			respondAuthError(c, http.StatusInternalServerError, err.Error())
			return
		}

		log.Printf("MFA setup initiated for: %s", userID)
		respondSuccess(c, http.StatusOK, gin.H{
			"secret":       secret,
			"qr_code_url":  qrURL,
			"backup_codes": []string(user.MFABackupCodes),
		})
	}
}

// ConfirmMFAHandler handles POST /api/v1/auth/mfa/confirm (protected).
func ConfirmMFAHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		var req totpRequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}

		if err := authService.ConfirmMFASetup(c.Request.Context(), userID, req.TOTPCode); err != nil {
			// Invalid code → 401; anything else (e.g. not set up) → 400.
			if strings.Contains(err.Error(), "Invalid TOTP code") {
				respondAuthError(c, http.StatusUnauthorized, err.Error())
			} else {
				respondAuthError(c, http.StatusBadRequest, err.Error())
			}
			return
		}

		log.Printf("MFA confirmed for: %s", userID)
		respondSuccess(c, http.StatusOK, gin.H{"message": "MFA confirmed and enabled"})
	}
}

// DisableMFAHandler handles POST /api/v1/auth/mfa/disable (protected). TOTP
// verification is required to disable.
func DisableMFAHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		var req totpRequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}

		ctx := c.Request.Context()
		valid, err := authService.VerifyMFA(ctx, userID, req.TOTPCode)
		if err != nil {
			respondAuthError(c, http.StatusBadRequest, err.Error())
			return
		}
		if !valid {
			respondAuthError(c, http.StatusUnauthorized, "Invalid TOTP code")
			return
		}
		if err := authService.DisableMFA(ctx, userID); err != nil {
			respondAuthError(c, http.StatusInternalServerError, err.Error())
			return
		}

		log.Printf("MFA disabled for: %s", userID)
		respondSuccess(c, http.StatusOK, gin.H{"message": "MFA disabled"})
	}
}

// LogoutHandler handles POST /api/v1/auth/logout (protected). JWTs are
// stateless, so this is a no-op kept for client convenience.
func LogoutHandler() gin.HandlerFunc {
	return func(c *gin.Context) {
		if userID, _, _, ok := GetUserFromContext(c); ok {
			log.Printf("User logged out: %s", userID)
		}
		clearAuthCookie(c)
		respondSuccess(c, http.StatusOK, gin.H{"message": "Logged out successfully"})
	}
}

// LogoutAllHandler handles POST /api/v1/auth/logout-all (protected): it ends
// every session the user has, on every device, including this one.
func LogoutAllHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		if err := authService.SignOutEverywhere(c.Request.Context(), userID); err != nil {
			respondAuthError(c, http.StatusInternalServerError, "could not end sessions")
			return
		}
		clearAuthCookie(c)
		respondSuccess(c, http.StatusOK, gin.H{"message": "Signed out everywhere"})
	}
}

// reissueSession gives the caller a fresh cookie after an action that ended
// all of the user's sessions (a password change), so they stay signed in here.
func reissueSession(c *gin.Context, authService *services.AuthService, userID uuid.UUID) {
	user, err := authService.GetUserByID(c.Request.Context(), userID)
	if err != nil {
		return
	}
	if token, err := authService.GenerateJWT(user); err == nil {
		setAuthCookie(c, token, int(authService.JWTExpiry().Seconds()))
	}
}

// GetCurrentUserHandler handles GET /api/v1/auth/me (protected).
func GetCurrentUserHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		user, err := authService.GetUserByID(c.Request.Context(), userID)
		if err != nil {
			respondAuthError(c, http.StatusNotFound, "user not found")
			return
		}
		respondSuccess(c, http.StatusOK, gin.H{
			"user_id":     user.ID,
			"username":    user.Username,
			"is_admin":    user.IsAdmin,
			"mfa_enabled": user.MFAEnabled,
			"net_tools":   user.NetTools,
			"last_login":  user.LastLogin,
			"theme": gin.H{
				"primary_color": defaultStr(user.ThemePrimaryColor, "#10b981"),
				"accent_color":  defaultStr(user.ThemeAccentColor, "#f59e0b"),
				"mode":          defaultStr(user.ThemeMode, "auto"),
			},
		})
	}
}

// defaultStr returns v, or fallback when v is empty.
func defaultStr(v, fallback string) string {
	if v == "" {
		return fallback
	}
	return v
}

// ChangePasswordHandler handles POST /api/v1/auth/password (protected).
func ChangePasswordHandler(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, _, ok := GetUserFromContext(c)
		if !ok {
			respondAuthError(c, http.StatusUnauthorized, "authentication required")
			return
		}
		var req changePasswordRequest
		if err := c.ShouldBindJSON(&req); err != nil {
			respondAuthError(c, http.StatusBadRequest, "invalid request body")
			return
		}
		if err := authService.ChangePassword(c.Request.Context(), userID, req.CurrentPassword, req.NewPassword); err != nil {
			respondAuthError(c, http.StatusBadRequest, err.Error())
			return
		}
		// Every other session has ended; keep this one signed in.
		reissueSession(c, authService, userID)
		log.Printf("Password changed for: %s", userID)
		respondSuccess(c, http.StatusOK, gin.H{"message": "Password updated successfully"})
	}
}

// AuthMiddleware validates the Bearer JWT and stores the user in the context.
func AuthMiddleware(authService *services.AuthService) gin.HandlerFunc {
	return func(c *gin.Context) {
		var tokenString string
		if header := c.GetHeader("Authorization"); strings.HasPrefix(header, "Bearer ") {
			// Bearer header still works for non-browser API clients (scripts,
			// future mobile app, etc.) - the SPA itself no longer sends one.
			tokenString = strings.TrimSpace(strings.TrimPrefix(header, "Bearer "))
		} else if cookie, err := c.Cookie(authCookieName); err == nil && cookie != "" {
			tokenString = cookie
		} else {
			c.AbortWithStatusJSON(http.StatusUnauthorized, gin.H{
				"success": false,
				"error":   gin.H{"code": http.StatusUnauthorized, "message": "missing or malformed Authorization header"},
			})
			return
		}

		claims, err := authService.VerifyJWT(tokenString)
		if err != nil {
			log.Printf("[auth] failed auth from %s: %v", c.ClientIP(), err)
			c.AbortWithStatusJSON(http.StatusUnauthorized, gin.H{
				"success": false,
				"error":   gin.H{"code": http.StatusUnauthorized, "message": "invalid or expired token"},
			})
			return
		}

		// Load the account on every request: is_admin comes from the database,
		// not the token, and a deleted account or a revoked token (password
		// changed, role changed, signed out everywhere) stops working at once.
		user, err := authService.UserForToken(c.Request.Context(), claims)
		if err != nil {
			msg := "invalid or expired token"
			if errors.Is(err, services.ErrSessionRevoked) {
				msg = "session has ended; sign in again"
			}
			c.AbortWithStatusJSON(http.StatusUnauthorized, gin.H{
				"success": false,
				"error":   gin.H{"code": http.StatusUnauthorized, "message": msg},
			})
			return
		}

		c.Set("user_id", user.ID)
		c.Set("username", user.Username)
		c.Set("is_admin", user.IsAdmin)
		// When the sign-in ends, for long-lived streams to stop with it.
		if exp, ok := claims["exp"].(float64); ok {
			c.Set("token_exp", time.Unix(int64(exp), 0))
		}
		c.Next()
	}
}

// RequireAdmin rejects non-admin users with 403. It must be mounted after
// AuthMiddleware, which populates the user id and is_admin context values.
//
// The token's claim is checked first and the account is then confirmed against
// the database. A token is valid for a day, so the claim alone would let a
// demoted or deleted administrator keep administrative access for that long
// after the change. The extra read only happens on administrative routes,
// which are a small share of traffic, and is a primary-key lookup.
//
// adminChecker is satisfied by *services.AuthService. Taking an interface
// keeps this testable without a database.
func RequireAdmin(users adminChecker) gin.HandlerFunc {
	return func(c *gin.Context) {
		userID, _, isAdmin, ok := GetUserFromContext(c)
		if !ok || !isAdmin {
			respondAuthError(c, http.StatusForbidden, "administrator access required")
			return
		}
		user, err := users.GetUserByID(c.Request.Context(), userID)
		if err != nil {
			// Cannot confirm the account, so the request does not proceed:
			// failing open here would defeat the check entirely.
			log.Printf("[auth] admin check for %s failed: %v", userID, err)
			respondAuthError(c, http.StatusForbidden, "administrator access required")
			return
		}
		if !user.IsAdmin {
			log.Printf("[auth] stale admin claim rejected for %s", user.Username)
			respondAuthError(c, http.StatusForbidden, "administrator access required")
			return
		}
		c.Next()
	}
}

// adminChecker looks a user up by id, so RequireAdmin can confirm the account
// still exists and is still an administrator.
type adminChecker interface {
	GetUserByID(ctx context.Context, id uuid.UUID) (*models.User, error)
}

// GetUserFromContext returns the authenticated user's id, username, and admin
// flag from the gin context (set by AuthMiddleware).
func GetUserFromContext(c *gin.Context) (userID uuid.UUID, username string, isAdmin bool, ok bool) {
	idVal, ok1 := c.Get("user_id")
	nameVal, ok2 := c.Get("username")
	adminVal, ok3 := c.Get("is_admin")
	if !ok1 || !ok2 || !ok3 {
		return uuid.Nil, "", false, false
	}
	id, _ := idVal.(uuid.UUID)
	name, _ := nameVal.(string)
	admin, _ := adminVal.(bool)
	return id, name, admin, true
}

// RegisterAuthRoutes mounts the auth endpoints: register/login/mfa-verify are
// public; the rest require a valid JWT.
func RegisterAuthRoutes(router *gin.Engine, authService *services.AuthService, settingsService *services.SettingsService) {
	public := router.Group("/api/v1/auth")
	// Credential endpoints are the brute-force surface: 10 attempts a minute per
	// IP, with a small burst so a mistyped password is not punished.
	authLimit := NewRateLimiter(10, time.Minute, 5).Middleware("auth", ByIP)
	public.POST("/register", authLimit, RegisterHandler(authService, settingsService))
	public.POST("/login", authLimit, LoginHandler(authService))
	public.POST("/mfa/verify", authLimit, VerifyMFAHandler(authService))
	public.GET("/status", AuthStatusHandler(authService, settingsService))

	protected := router.Group("/api/v1/auth")
	protected.Use(AuthMiddleware(authService))
	protected.POST("/mfa/setup", SetupMFAHandler(authService))
	protected.POST("/mfa/confirm", ConfirmMFAHandler(authService))
	protected.POST("/mfa/disable", DisableMFAHandler(authService))
	protected.POST("/password", ChangePasswordHandler(authService))
	protected.POST("/logout", LogoutHandler())
	protected.POST("/logout-all", LogoutAllHandler(authService))
	protected.GET("/me", GetCurrentUserHandler(authService))
}
