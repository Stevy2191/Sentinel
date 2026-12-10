package models

import (
	"database/sql/driver"
	"encoding/json"
	"fmt"
	"time"

	"github.com/google/uuid"
)

// Audited actions.
const (
	ActionReportCreated      = "report_created"
	ActionReportDeleted      = "report_deleted"
	ActionScheduleCreated    = "schedule_created"
	ActionScheduleUpdated    = "schedule_updated"
	ActionScheduleDeleted    = "schedule_deleted"
	ActionScheduleRun        = "schedule_run"
	ActionShareLinkCreated   = "share_link_created"
	ActionShareLinkRevoked   = "share_link_revoked"
	ActionSiteCreated        = "site_created"
	ActionSiteUpdated        = "site_updated"
	ActionSiteDeleted        = "site_deleted"
	ActionSiteShared         = "site_shared"
	ActionSiteUnshared       = "site_unshared"
	ActionSiteNotesUpdated   = "site_notes_updated"
	ActionSiteNetworkCreated = "site_network_created"
	ActionSiteNetworkUpdated = "site_network_updated"
	ActionSiteNetworkDeleted = "site_network_deleted"
	ActionSiteCircuitCreated = "site_circuit_created"
	ActionSiteCircuitUpdated = "site_circuit_updated"
	ActionSiteCircuitDeleted = "site_circuit_deleted"

	ActionCredentialCreated = "snmp_credential_created"
	ActionCredentialUpdated = "snmp_credential_updated"
	ActionCredentialDeleted = "snmp_credential_deleted"
	ActionDeviceCreated     = "device_created"
	ActionDeviceUpdated     = "device_updated"
	ActionDeviceDeleted     = "device_deleted"

	ActionMIBUploaded    = "mib_uploaded"
	ActionMIBDeleted     = "mib_deleted"
	ActionProfileCreated = "metric_profile_created"
	ActionProfileUpdated = "metric_profile_updated"
	ActionProfileDeleted = "metric_profile_deleted"
	ActionMetricCreated  = "custom_metric_created"
	ActionMetricUpdated  = "custom_metric_updated"
	ActionMetricDeleted  = "custom_metric_deleted"

	ActionFaceplateLayoutSaved   = "faceplate_layout_saved"
	ActionFaceplateLayoutDeleted = "faceplate_layout_deleted"

	ActionEndpointNamed = "endpoint_named"

	ActionDashboardCreated     = "dashboard_created"
	ActionDashboardUpdated     = "dashboard_updated"
	ActionDashboardDeleted     = "dashboard_deleted"
	ActionDashboardShared      = "dashboard_shared"
	ActionDashboardUnshared    = "dashboard_unshared"
	ActionDashboardLinkCreated = "dashboard_link_created"
	ActionDashboardLinkRevoked = "dashboard_link_revoked"

	ActionSiteMapEdited      = "site_map_edited"
	ActionSiteMapLinkCreated = "site_map_link_created"
	ActionSiteMapLinkRevoked = "site_map_link_revoked"

	ActionToolRunStarted          = "tool_run_started"
	ActionToolRunFinished         = "tool_run_finished"
	ActionToolRunRefused          = "tool_run_refused"
	ActionNetToolsSettingsUpdated = "net_tools_settings_updated"
	ActionUserNetToolsChanged     = "user_net_tools_changed"
	ActionAgentToolsChanged       = "agent_tools_changed"

	ActionStatusPageCreated        = "status_page_created"
	ActionStatusPageUpdated        = "status_page_updated"
	ActionStatusPageDeleted        = "status_page_deleted"
	ActionStatusPageMonitorAdded   = "status_page_monitor_added"
	ActionStatusPageMonitorRemoved = "status_page_monitor_removed"
)

// Audited resource types.
const (
	ResourceReport    = "report"
	ResourceSchedule  = "schedule"
	ResourceShareLink = "share_link"
	ResourceSite      = "site"

	ResourceSNMPCredential = "snmp_credential"
	ResourceDevice         = "device"

	ResourceMIBModule     = "mib_module"
	ResourceMetricProfile = "metric_profile"
	ResourceCustomMetric  = "custom_metric"

	ResourceFaceplateLayout = "faceplate_layout"

	ResourceEndpoint = "endpoint"

	ResourceDashboard = "dashboard"
	ResourceSiteMap   = "site_map"

	ResourceToolRun  = "tool_run"
	ResourceSettings = "settings"
	ResourceUser     = "user"
	ResourceAgent    = "agent"

	ResourceStatusPage = "status_page"
)

// AuditChanges is the JSONB detail on an audit entry. For an update it carries
// Before and After; for a create or delete, Summary describes the row.
type AuditChanges struct {
	Before  map[string]any `json:"before,omitempty"`
	After   map[string]any `json:"after,omitempty"`
	Summary map[string]any `json:"summary,omitempty"`
}

// Value serializes the changes to JSON for storage.
func (a AuditChanges) Value() (driver.Value, error) {
	return json.Marshal(a)
}

// Scan deserializes a JSONB value into the changes.
func (a *AuditChanges) Scan(value any) error {
	if value == nil {
		*a = AuditChanges{}
		return nil
	}
	data, err := asBytes(value)
	if err != nil {
		return fmt.Errorf("scanning AuditChanges: %w", err)
	}
	return json.Unmarshal(data, a)
}

// AuditEntry is one recorded action.
type AuditEntry struct {
	ID uuid.UUID `json:"id" gorm:"column:id;type:uuid;default:gen_random_uuid();primaryKey"`
	// UserID is nil once the account is deleted; Username preserves who it was.
	UserID       *uuid.UUID   `json:"user_id" gorm:"column:user_id;type:uuid"`
	Username     string       `json:"username" gorm:"column:username"`
	Action       string       `json:"action" gorm:"column:action;not null"`
	ResourceType string       `json:"resource_type" gorm:"column:resource_type;not null"`
	ResourceID   *uuid.UUID   `json:"resource_id" gorm:"column:resource_id;type:uuid"`
	Changes      AuditChanges `json:"changes" gorm:"column:changes;type:jsonb"`
	IPAddress    string       `json:"ip_address" gorm:"column:ip_address"`
	CreatedAt    time.Time    `json:"created_at" gorm:"column:created_at;autoCreateTime"`
}

// TableName tells GORM which table backs the AuditEntry model.
func (AuditEntry) TableName() string {
	return "audit_log"
}
