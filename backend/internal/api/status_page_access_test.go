package api

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"

	"github.com/Stevy2191/Sentinel/backend/internal/models"
)

// Status-page changes are admin-only (#12). A non-admin must be refused on
// every write route before the handler runs; the handlers' services are nil
// here, so reaching one would panic and fail the test.
func TestStatusPageWritesRequireAdmin(t *testing.T) {
	gin.SetMode(gin.TestMode)
	r := gin.New()
	rg := r.Group("/api/v1", func(c *gin.Context) {
		c.Set("user_id", uuid.New())
		c.Set("username", "member")
		c.Set("is_admin", false)
	})
	RegisterStatusPageRoutes(rg, nil, nil, nil, nil, stubUsers{user: &models.User{IsAdmin: false}})

	mid := uuid.NewString()
	for _, tc := range []struct{ method, path, body string }{
		{http.MethodPost, "/api/v1/status-pages", `{"slug":"x","name":"x"}`},
		{http.MethodPut, "/api/v1/status-pages/x", `{"published":true}`},
		{http.MethodDelete, "/api/v1/status-pages/x", ``},
		{http.MethodPost, "/api/v1/status-pages/x/monitors", `{"monitor_id":"` + mid + `"}`},
		{http.MethodDelete, "/api/v1/status-pages/x/monitors/" + mid, ``},
		{http.MethodPatch, "/api/v1/status-pages/x/monitors/" + mid + "/position", `{"position":1}`},
	} {
		w := httptest.NewRecorder()
		req := httptest.NewRequest(tc.method, tc.path, strings.NewReader(tc.body))
		req.Header.Set("Content-Type", "application/json")
		r.ServeHTTP(w, req)
		if w.Code != http.StatusForbidden {
			t.Errorf("%s %s as non-admin: status %d, want 403", tc.method, tc.path, w.Code)
		}
	}
}
