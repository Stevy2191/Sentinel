//! The HTTP API under `/api/v2`. Conventions (developer notes in
//! `v2/docs/dev/api.md`):
//!
//! - Handlers return `Result<Json<T>, ApiError>`; errors always have the
//!   shape `{"error": {"code", "message", "fields"?, "request_id"?}}`.
//! - Request bodies are read with [`ApiJson`] (JSON only).
//! - Every handler has a `#[utoipa::path]` and is listed in [`ApiDoc`], so
//!   `/api/v2/openapi.json` describes the whole API. A test checks that
//!   every documented path is served.

pub mod address_search;
pub mod address_use;
pub mod agent;
pub mod agents;
pub mod alerts;
pub mod assistants;
pub mod audit;
pub mod auth;
pub mod auto_add;
pub mod backups;
pub mod certificates;
pub mod changes;
pub mod circuits;
pub mod configs;
pub mod connected;
pub mod credentials;
pub mod custom_fields;
pub mod device_profiles;
pub mod devices;
pub mod directory;
pub mod discovery;
pub mod downtimes;
pub mod error;
pub mod find;
pub mod folders;
pub mod found;
pub mod front_panels;
pub mod graphs;
pub mod help;
pub mod history;
pub mod host_groups;
pub mod hosts;
pub mod ip_sla;
pub mod jacks;
pub mod latency;
pub mod links;
pub mod live;
pub mod maps;
pub mod mcp;
pub mod media;
pub mod mibs;
pub mod microsoft;
pub mod nagios;
pub mod net_tools;
pub mod oauth;
pub mod offers;
pub mod on_call;
pub mod outside;
pub mod outside_routes;
pub mod overview;
pub mod overview_boxes;
pub mod overview_pages;
pub mod own_credentials;
pub mod parents;
pub mod passkeys;
pub mod ports;
pub mod problems;
pub mod profile;
pub mod push;
pub mod redundancy;
pub mod reports;
pub mod request;
pub mod retired;
pub mod rules;
pub mod security;
pub mod server_page;
pub mod services;
pub mod settings;
pub mod setup;
pub mod several;
pub mod site_map;
pub mod snmp_checks;
pub mod snmp_tool;
pub mod status;
pub mod surveillance;
pub mod system;
pub mod tags;
pub mod tickets;
pub mod time_periods;
pub mod tokens;
pub mod tools;
pub mod triggers;
pub mod tunnels;
pub mod user_groups;
pub mod users;
pub mod versions;
pub mod views;
pub mod virt;
pub mod webhooks;
pub mod whereabouts;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, State};
use axum::routing::get;
use axum::{Json, Router, middleware};
use ipnet::IpNet;
use sentinel_core::{Health, HealthState};
use sentinel_store::Store;
use utoipa::OpenApi;

pub use error::{ApiError, ApiJson, ErrorBody};

use crate::accounts::Accounts;
use crate::settings::Settings;

/// Largest request body the API accepts.
pub const MAX_BODY: usize = 1024 * 1024;

/// Shared state for every handler. Cheap to clone.
#[derive(Clone, Debug)]
pub struct AppState {
    /// The database.
    pub store: Store,
    /// Settings (read per use).
    pub settings: Settings,
    /// Folder of the built web UI, if any.
    pub web_dir: Option<PathBuf>,
    /// Proxies whose `X-Forwarded-*` headers are believed.
    pub trusted_proxies: Arc<[IpNet]>,
    /// Accounts and passwords.
    pub accounts: Accounts,
    /// The check scheduler, for Check now; `None` where it is not running
    /// (tests, commands).
    pub checks: Option<crate::scheduler::Scheduler>,
    /// Where push pings go (D8).
    pub push: crate::push::PushIntake,
    /// Tells open browser tabs what changed.
    pub live: crate::live::Live,
    /// Asks network devices.
    pub snmp: sentinel_snmp::Snmp,
    /// The network tools that run.
    pub tools: crate::tools::Tools,
}

/// The OpenAPI document. Add every new handler to `paths(...)`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Sentinel API",
        description = "Sentinel REST API. All errors use the ErrorBody shape.",
        license(name = "AGPL-3.0-only")
    ),
    paths(
        health,
        backups::read,
        backups::create,
        backups::details,
        backups::download,
        backups::restore,
        backups::key_saved,
        backups::test_copies,
        backups::upload_start,
        backups::upload_part,
        backups::upload_finish,
        auth::sign_in,
        nagios::preview,
        nagios::import,
        nagios::compare,
        directory::overview,
        directory::sync,
        directory::test,
        directory::person,
        directory::search,
        directory::add_group,
        directory::change_group,
        directory::remove_group,
        microsoft::options,
        microsoft::setup,
        microsoft::sign_in,
        microsoft::test,
        microsoft::finish,
        microsoft::groups,
        microsoft::add_group,
        microsoft::change_group,
        microsoft::remove_group,
        auth::sign_out,
        auth::sign_out_everywhere,
        auth::me,
        auth::change_password,
        auth::mfa_status,
        auth::mfa_verify,
        auth::mfa_authenticator_setup,
        auth::mfa_authenticator_confirm,
        auth::mfa_recovery_codes,
        profile::change_preferences,
        profile::sessions,
        profile::end_session,
        profile::sign_out_others,
        profile::authenticator_start,
        profile::authenticator_confirm,
        passkeys::list,
        passkeys::remove,
        passkeys::register_start,
        passkeys::register_finish,
        passkeys::verify_start,
        passkeys::verify_finish,
        passkeys::sign_in_start,
        passkeys::sign_in_finish,
        links::reset_request,
        links::reset_check,
        links::reset_finish,
        links::invitation_check,
        links::invitation_accept,
        links::acknowledge_check,
        links::acknowledge,
        help::list,
        help::read,
        help::create,
        help::update,
        help::remove,
        help::preview,
        help::add_image,
        help::image,
        live::live,
        history::state_changes,
        history::problems,
        history::changes,
        history::metrics,
        tools::ping,
        tools::traceroute,
        snmp_tool::ask,
        net_tools::start,
        net_tools::list,
        net_tools::read,
        net_tools::stop,
        net_tools::makers,
        net_tools::places,
        status::hosts,
        status::services,
        status::hosts_csv,
        status::host_kinds,
        status::services_csv,
        status::host_graph,
        status::service_graph,
        changes::list,
        changes::preview,
        changes::activate,
        changes::discard,
        versions::list,
        versions::document,
        versions::preview,
        versions::restore,
        versions::export,
        versions::preview_import,
        versions::import,
        views::list,
        views::save,
        views::remove,
        folders::list,
        folders::create,
        folders::read,
        folders::update,
        folders::deletion,
        folders::remove,
        folders::move_folder,
        folders::settings,
        folders::set_setting,
        folders::unset_setting,
        hosts::list,
        hosts::create,
        hosts::read,
        hosts::update,
        hosts::remove,
        hosts::move_host,
        hosts::set_state,
        hosts::check_now,
        hosts::pauses,
        hosts::settings,
        hosts::set_setting,
        hosts::unset_setting,
        hosts::bulk_preview,
        hosts::bulk_apply,
        hosts::clone_host,
        services::list,
        services::create,
        services::read,
        services::update,
        services::set_state,
        services::remove,
        services::new_push_token,
        system::read,
        system::history,
        system::heartbeat,
        system::about,
        system::check_updates,
        system::update_now,
        parents::place,
        parents::set_place,
        parents::list,
        parents::accept,
        parents::decline,
        overview::read,
        overview_boxes::read,
        overview_pages::list,
        overview_pages::create,
        overview_pages::update,
        overview_pages::remove,
        surveillance::read,
        maps::list,
        address_search::read,
        address_search::find,
        site_map::places,
        site_map::read,
        maps::of_host,
        maps::read,
        maps::tidy,
        maps::undo,
        maps::save,
        maps::preview,
        problems::list,
        problems::csv,
        problems::read,
        problems::events,
        problems::act,
        problems::symptoms,
        problems::runbook,
        hosts::set_alerts,
        services::dependencies,
        services::runbook,
        services::set_runbook,
        services::set_dependencies,
        hosts::relatives,
        hosts::set_relatives,
        hosts::around,
        hosts::set_around,
        hosts::relative_choices,
        alerts::my_media,
        alerts::add_my_media,
        alerts::change_my_media,
        alerts::remove_my_media,
        alerts::test_my_media,
        alerts::user_media,
        alerts::add_user_media,
        alerts::change_user_media,
        alerts::remove_user_media,
        alerts::test_user_media,
        alerts::channels,
        alerts::channel,
        alerts::create_channel,
        alerts::update_channel,
        alerts::remove_channel,
        alerts::test_channel,
        alerts::list_actions,
        alerts::create_action,
        alerts::update_action,
        alerts::remove_action,
        alerts::replay_action,
        alerts::list_templates,
        alerts::save_template,
        alerts::reset_template,
        alerts::preview_template,
        alerts::log,
        alerts::log_csv,
        alerts::problem_alerts,
        tickets::read,
        tickets::connect,
        tickets::save,
        tickets::disconnect,
        tickets::test,
        tickets::organizations,
        tickets::departments,
        tickets::people,
        tickets::fields,
        problems::ticket,
        configs::list,
        configs::copy_all,
        configs::changes,
        configs::rule_list,
        configs::rule_create,
        configs::rule_update,
        configs::rule_delete,
        configs::of_host,
        configs::copy_one,
        configs::accept_key,
        configs::compare,
        configs::text,
        configs::original,
        credentials::list,
        credentials::choices,
        credentials::read,
        credentials::create,
        credentials::update,
        credentials::remove,
        credentials::test,
        own_credentials::list,
        own_credentials::create,
        own_credentials::update,
        own_credentials::remove,
        own_credentials::test,
        devices::detect,
        media::test,
        devices::around,
        media::of_host,
        media::watching,
        media::watched,
        virt::list,
        virt::test,
        virt::add,
        virt::machines,
        virt::add_machines,
        virt::ignore,
        virt::restore,
        virt::same_machine,
        virt::same_node,
        virt::add_node,
        virt::of_host,
        devices::of_host,
        devices::inventory,
        offers::list,
        offers::decide,
        offers::changed,
        offers::elsewhere,
        offers::decide_on_several,
        ports::ports,
        ports::graph,
        ports::months,
        ports::set_role,
        ports::neighbors,
        connected::connected,
        whereabouts::whereabouts,
        whereabouts::moved_hosts,
        tunnels::list,
        ip_sla::operations,
        ip_sla::classes,
        find::search,
        find::list,
        find::details,
        ports::values,
        server_page::server,
        reports::list,
        reports::create,
        reports::read,
        reports::change,
        reports::remove,
        reports::make_final,
        reports::reopen,
        reports::layout,
        reports::email,
        reports::file,
        reports::follow_ups,
        reports::add_follow_up,
        reports::change_follow_up,
        reports::remove_follow_up,
        reports::look,
        reports::people,
        reports::logo_version,
        reports::logo,
        reports::set_logo,
        reports::remove_logo,
        reports::setups,
        reports::setup,
        reports::add_setup,
        reports::change_setup,
        reports::remove_setup,
        reports::make,
        reports::preview,
        reports::cause,
        reports::set_cause,
        webhooks::list,
        webhooks::read,
        webhooks::create,
        webhooks::update,
        webhooks::remove,
        webhooks::renew_key,
        webhooks::test,
        webhooks::deliveries,
        webhooks::resend,
        time_periods::list,
        time_periods::create,
        time_periods::update,
        time_periods::remove,
        user_groups::list,
        user_groups::create,
        user_groups::update,
        user_groups::remove,
        found::list,
        found::add,
        found::ignore,
        found::restore,
        found::remove,
        circuits::choices,
        discovery::policies,
        discovery::create_policy,
        discovery::update_policy,
        discovery::remove_policy,
        discovery::scans,
        discovery::create_scan,
        discovery::update_scan,
        discovery::remove_scan,
        discovery::run_scan,
        discovery::stop_scan,
        discovery::scan_runs,
        auto_add::list,
        auto_add::create,
        auto_add::update,
        auto_add::remove,
        auto_add::matches,
        auto_add::added,
        certificates::list,
        certificates::watch,
        circuits::list,
        circuits::create,
        circuits::update,
        circuits::remove,
        redundancy::list,
        redundancy::create,
        redundancy::read,
        redundancy::update,
        redundancy::remove,
        several::read,
        several::look,
        several::add,
        snmp_checks::look,
        snmp_checks::profile,
        mibs::list,
        mibs::add,
        mibs::remove,
        mibs::problems,
        mibs::module,
        mibs::tree,
        mibs::search,
        device_profiles::list,
        device_profiles::read,
        device_profiles::preview,
        device_profiles::save,
        device_profiles::remove,
        device_profiles::test,
        front_panels::list,
        front_panels::save,
        front_panels::remove,
        jacks::list,
        jacks::read,
        jacks::import,
        jacks::set,
        address_use::list,
        address_use::look,
        address_use::read,
        address_use::write,
        address_use::remove,
        latency::list,
        latency::read,
        outside::list,
        outside::known,
        outside::look,
        outside::create,
        outside::change,
        outside::forget,
        outside::check_now,
        outside_routes::history,
        outside_routes::one,
        graphs::values,
        graphs::data,
        graphs::list,
        graphs::create,
        graphs::update,
        graphs::remove,
        custom_fields::list,
        custom_fields::create,
        custom_fields::update,
        custom_fields::remove,
        custom_fields::host_fields,
        custom_fields::set_host_fields,
        retired::list,
        retired::keep,
        retired::remove,
        on_call::read,
        on_call::save,
        on_call::remove,
        on_call::add_cover,
        on_call::remove_cover,
        downtimes::list,
        downtimes::read,
        downtimes::places,
        downtimes::create,
        downtimes::update,
        downtimes::end,
        downtimes::list_series,
        downtimes::read_series,
        downtimes::create_series,
        downtimes::update_series,
        downtimes::end_series,
        downtimes::skip_day,
        downtimes::calendar,
        downtimes::summary,
        problems::list_comments,
        problems::add_comment,
        problems::remove_comment,
        assistants::read, assistants::add, assistants::change, assistants::new_key, assistants::remove,
        assistants::sign_in_check, assistants::sign_in_allow,
        assistants::list,
        assistants::approve,
        assistants::reject,
        assistants::activity,
        audit::list,
        audit::export,
        audit::verify,
        settings::list,
        settings::change,
        settings::test_mail,
        triggers::list,
        triggers::create,
        triggers::check,
        triggers::test,
        triggers::read,
        triggers::update,
        triggers::remove,
        push::ping,
        agent::speak,
        agents::list,
        agents::approve,
        agents::revoke,
        agents::new_key,
        agents::update,
        agents::look,
        agents::programs,
        agents::tokens,
        agents::create_token,
        agents::revoke_token,
        setup::status,
        setup::account,
        setup::restore_start,
        setup::restore_part,
        setup::restore,
        setup::restore_state,
        setup::basics,
        setup::finish,
        users::permissions,
        users::list_roles,
        users::create_role,
        users::update_role,
        users::delete_role,
        users::list_users,
        users::create_user,
        users::update_user,
        users::delete_user,
        users::reset_password,
        users::reset_second_step,
        users::set_access,
        users::list_invitations,
        users::invite,
        users::revoke,
        tokens::list,
        tokens::create,
        tokens::revoke,
        host_groups::list,
        host_groups::read,
        host_groups::members,
        host_groups::create,
        host_groups::update,
        host_groups::remove,
        host_groups::host_groups,
        rules::sets,
        rules::list,
        rules::create,
        rules::reorder,
        rules::read,
        rules::update,
        rules::remove,
        rules::explain,
        tags::list_groups,
        tags::create_group,
        tags::update_group,
        tags::delete_group,
        tags::reset,
        tags::label_keys,
        tags::host_labels,
        tags::set_host_labels,
        tags::needs_a_look,
        tags::accept,
        tags::dismiss,
        tags::host_tags,
        tags::set_host_tag,
        tags::unset_host_tag,
        tags::folder_tags,
        tags::set_folder_tag,
        tags::unset_folder_tag
    ),
    components(schemas(
        ErrorBody,
        Health,
        HealthState,
        auth::SignInRequest,
        auth::MfaView,
        nagios::ImportRunRequest,
        crate::nagios::ImportRequest,
        crate::nagios::PlanView,
        crate::nagios::compare::CompareRequest,
        crate::nagios::compare::CompareView,
        directory::DirectoryView,
        directory::DirectorySyncView,
        directory::DirectoryGroupView,
        directory::DirectoryGroupRequest,
        directory::DirectoryTestView,
        directory::DirectoryServerView,
        directory::DirectoryPersonRequest,
        directory::DirectoryPersonView,
        directory::DirectoryEntryView,
        microsoft::SignInOptions,
        microsoft::MicrosoftSetup,
        microsoft::TripView,
        microsoft::FinishRequest,
        microsoft::FinishView,
        microsoft::MicrosoftTest,
        microsoft::MicrosoftGroupView,
        microsoft::MicrosoftGroupRequest,
        auth::SessionView,
        auth::MeView,
        auth::AccessView,
        auth::UserView,
        auth::ChangePasswordRequest,
        auth::SignInView,
        auth::NextStep,
        auth::SecondSteps,
        auth::MfaCodeRequest,
        auth::RecoveryCodesView,
        passkeys::CeremonyView,
        folders::SiteRequest,
        folders::FolderRequest,
        folders::NewFolderRequest,
        folders::MoveRequest,
        folders::SettingValueRequest,
        crate::folders::FolderListing,
        crate::folders::FolderView,
        crate::folders::SiteView,
        crate::folders::EffectiveSetting,
        crate::folders::deletion::Deletion,
        crate::folders::deletion::FolderInside,
        crate::folders::deletion::InTheWay,
        crate::folders::deletion::Blocker,
        crate::folders::resolve::Source,
        hosts::HostRequest,
        hosts::NewHostRequest,
        hosts::MoveHostRequest,
        hosts::StateRequest,
        hosts::CheckNowReply,
        hosts::HostSettingRequest,
        hosts::BulkApplyRequest,
        hosts::CloneRequest,
        crate::services::ServiceView,
        crate::services::ServiceInput,
        crate::services::ServiceUpdate,
        crate::services::ServiceKind,
        crate::services::CheckStatus,
        crate::services::PushInfo,
        crate::services::PushToken,
        crate::health::SystemHealth,
        crate::heartbeat::Heartbeat,
        crate::health::Monitored,
        crate::health::PollLag,
        crate::health::Intake,
        crate::health::Component,
        crate::health::Storage,
        crate::machine::Machine,
        crate::machine::Space,
        crate::triggers::TriggerView,
        crate::triggers::TriggerStatus,
        crate::triggers::TriggerInput,
        crate::triggers::CheckRequest,
        crate::triggers::CheckAnswer,
        crate::triggers::ExprProblem,
        crate::triggers::MetricFound,
        crate::triggers::TestRequest,
        crate::triggers::TestAnswer,
        crate::triggers::FiredPeriod,
        overview::OverviewView,
        overview_boxes::BoxesView,
        overview_pages::OverviewPageView,
        overview_pages::OverviewPageInput,
        overview::TrendStep,
        overview::NoisyCheck,
        overview::Availability,
        overview::AvailabilityOf,
        maps::MapChoice,
        address_search::AddressSearch,
        address_search::AddressQuery,
        crate::maps::search::Found,
        crate::maps::search::Service,
        site_map::Places,
        site_map::SiteLink,
        site_map::SiteCircuit,
        site_map::SitesMap,
        site_map::SiteOnMap,
        site_map::LinkEnd,
        crate::maps::tiles::Tiles,
        maps::HostMap,
        maps::MapView,
        maps::MapSite,
        maps::MapDevice,
        maps::MapLink,
        maps::MapEnd,
        maps::Tidied,
        maps::ViewRequest,
        maps::MapChange,
        maps::MapSpot,
        maps::MapService,
        maps::ChangeRequest,
        maps::ChangesRequest,
        sentinel_map::Drawing,
        surveillance::SurveillanceView,
        surveillance::SiteHealth,
        surveillance::HealthCell,
        problems::ProblemPage,
        problems::ProblemView,
        problems::Acknowledged,
        problems::Ticket,
        problems::ProblemEvent,
        problems::CommentView,
        problems::CommentRequest,
        crate::problems::ActionRequest,
        crate::problems::Action,
        crate::problems::ActionResult,
        crate::problems::Skipped,
        alerts::Queued,
        alerts::TestInput,
        alerts::LogEntry,
        alerts::LogPage,
        crate::alerts::ProblemAlerts,
        changes::WaitingView,
        changes::WaitingChange,
        changes::SettingBecomes,
        changes::HostBecomes,
        changes::PendingPlan,
        changes::PreviewRequest,
        changes::ActivateRequest,
        error::HeldBody,
        crate::versions::VersionView,
        crate::versions::RestorePlan,
        crate::versions::ConfigChange,
        crate::versions::Kept,
        crate::versions::Part,
        crate::versions::Happened,
        versions::RestoreRequest,
        versions::ImportRequest,
        crate::versions::ImportPlan,
        crate::versions::RuleReach,
        crate::versions::Section,
        crate::help::ArticleInput,
        crate::help::ArticleSource,
        crate::help::ArticleView,
        crate::help::Runbook,
        crate::help::ServiceRunbook,
        crate::markdown::Section,
        help::ArticlePreviewRequest,
        help::ArticlePreview,
        help::ImageRequest,
        help::ImageAdded,
        services::RunbookRequest,
        crate::alerts::ack::AckView,
        crate::alerts::ack::AckProblem,
        crate::alerts::EscalationView,
        crate::tickets::Choice,
        crate::tickets::FieldValue,
        crate::tickets::UsedFields,
        crate::tickets::Place,
        crate::tickets::Routing,
        crate::tickets::DeskSettings,
        crate::tickets::DeskInput,
        crate::tickets::DeskView,
        crate::tickets::ConnectInput,
        crate::tickets::TestInput,
        crate::tickets::TestTicket,
        crate::tickets::ProblemTicket,
        crate::tickets::TicketState,
        crate::alerts::actions::OpenTicket,
        configs::BrokenRule,
        configs::DeviceCopy,
        configs::ConfigVersion,
        configs::RuleResult,
        configs::DeviceKey,
        configs::HostConfig,
        configs::Asked,
        configs::CopyAsk,
        configs::AcceptKey,
        configs::ConfigDiff,
        configs::ConfigText,
        configs::ConfigChange,
        configs::ConfigChanges,
        configs::RuleView,
        crate::configs::plan::CopyState,
        crate::configs::rules::RuleState,
        crate::configs::rules::RuleInput,
        crate::configs::rules::FoundLine,
        sentinel_configs::Hunk,
        sentinel_configs::DiffLine,
        sentinel_configs::LineKind,
        crate::credentials::CredentialInput,
        crate::credentials::CredentialView,
        crate::credentials::CredentialChoice,
        crate::credentials::Allowed,
        crate::credentials::LastUse,
        crate::credentials::Named,
        credentials::TestInput,
        credentials::TestReply,
        own_credentials::OwnTest,
        crate::own_credentials::OwnInput,
        crate::own_credentials::OwnCredential,
        devices::DetectInput,
        media::MediaTest,
        media::MediaTestReply,
        media::HostMedia,
        media::Watching,
        media::StreamView,
        media::WatchHistory,
        media::WatchedView,
        virt::HostRef,
        virt::VirtNode,
        virt::VirtStorage,
        virt::VirtCluster,
        virt::VirtBackup,
        virt::VirtSame,
        virt::VirtMachine,
        virt::VirtMove,
        virt::HostMachine,
        virt::OnNode,
        virt::HostNode,
        virt::HostVirt,
        virt::VirtTest,
        virt::VirtCertificate,
        virt::VirtFound,
        virt::AddVirt,
        virt::AddedVirt,
        virt::AddMachines,
        virt::AddMachinesReply,
        virt::MachineIds,
        virt::IsSame,
        virt::AddNode,
        devices::DetectReply,
        devices::AroundInput,
        crate::connections::around::Around,
        crate::connections::around::AroundRequest,
        crate::connections::around::Near,
        crate::connections::around::Placed,
        crate::connections::around::Side,
        devices::Offer,
        devices::TriedCredential,
        devices::HostDevice,
        devices::KnownDevice,
        devices::DeviceFacts,
        devices::DeviceChange,
        devices::ProfileName,
        offers::DeviceOffers,
        offers::DeviceOffer,
        offers::Ignored,
        offers::GoneCheck,
        offers::OfferKey,
        offers::OfferDecision,
        offers::ChangedDevice,
        offers::SeveralDecision,
        offers::OfferedElsewhere,
        ports::Port,
        server_page::ServerView,
        server_page::DiskView,
        ports::PortMonth,
        ports::PortMonths,
        ports::RoleRequest,
        ports::PortRef,
        ports::NeighborView,
        connected::Connected,
        whereabouts::Whereabouts,
        whereabouts::AtSite,
        whereabouts::CannotTell,
        whereabouts::Moved,
        whereabouts::MovedHost,
        tunnels::VpnTunnel,
        ip_sla::SlaOperation,
        ip_sla::QosClass,
        ip_sla::Qos,
        find::FoundDevices,
        find::FoundDevice,
        find::FoundPlace,
        find::FindList,
        find::FoundLine,
        find::FoundDetails,
        find::WasThere,
        find::WayStep,
        net_tools::ToolAsk,
        net_tools::ToolRun,
        net_tools::ToolRunDetails,
        net_tools::ToolRuns,
        net_tools::ToolStarted,
        net_tools::MacMaker,
        net_tools::FromPlace,
        net_tools::Place,
        net_tools::PlaceAddress,
        net_tools::RanFrom,
        crate::tools::job::Tool,
        crate::tools::job::With,
        crate::tools::job::Options,
        crate::tools::found::Found,
        crate::tools::found::PingAnswer,
        crate::tools::found::PathStep,
        crate::tools::found::PortFound,
        crate::tools::found::CertificateFound,
        connected::Station,
        connected::StationAddress,
        ports::Bundle,
        ports::BundlePort,
        ports::Neighbors,
        ports::DeviceValueView,
        reports::ReportRow,
        reports::ReportPerson,
        reports::ReportRef,
        reports::FollowUpView,
        reports::ReportVersion,
        reports::ReportView,
        reports::ReportRequest,
        reports::ReportMade,
        reports::ReportChange,
        reports::ReportEmail,
        reports::FollowUpRequest,
        reports::LogoVersion,
        reports::LogoRequest,
        reports::SavedReportView,
        reports::ProblemCause,
        crate::reports::Line,
        crate::reports::Choice,
        crate::reports::setup::Kind,
        crate::reports::setup::Every,
        crate::reports::setup::Period,
        crate::reports::setup::Covers,
        crate::reports::setup::Order,
        crate::reports::setup::Show,
        crate::reports::setup::Per,
        crate::reports::setup::Note,
        crate::reports::setup::Part,
        crate::reports::setup::Schedule,
        crate::reports::setup::Look,
        crate::reports::setup::Format,
        crate::reports::setup::Setup,
        sentinel_report::Document,
        sentinel_report::Fact,
        sentinel_report::Look,
        sentinel_report::Paper,
        sentinel_report::Section,
        sentinel_report::Block,
        sentinel_report::Figure,
        sentinel_report::Column,
        sentinel_report::Cell,
        sentinel_report::Tone,
        sentinel_report::Bar,
        sentinel_report::DayRow,
        crate::webhooks::WebhookInput,
        crate::webhooks::HeaderInput,
        crate::webhooks::WebhookView,
        crate::webhooks::WebhookKey,
        crate::webhooks::DeliveryView,
        crate::alerts::StepView,
        crate::alerts::channels::ChannelInput,
        crate::alerts::channels::ChannelDetail,
        crate::alerts::media::ChannelView,
        crate::alerts::media::MediaInput,
        crate::alerts::media::MediaView,
        crate::alerts::replay::ReplayInput,
        crate::alerts::replay::Replay,
        crate::alerts::replay::ReplayEntry,
        crate::alerts::replay::Told,
        crate::alerts::templates::Templates,
        crate::alerts::templates::Changed,
        crate::alerts::templates::TemplateInput,
        crate::alerts::templates::Preview,
        crate::alerts::message::Standard,
        crate::alerts::message::Macro,
        crate::alerts::actions::ActionInput,
        crate::alerts::actions::ActionView,
        crate::alerts::actions::Condition,
        crate::alerts::actions::ConditionKind,
        crate::alerts::actions::Recipient,
        crate::alerts::actions::Send,
        crate::alerts::actions::Step,
        crate::time_periods::TimePeriodInput,
        crate::time_periods::TimePeriodView,
        crate::time_periods::Hours,
        crate::time_periods::Special,
        crate::time_periods::Day,
        crate::user_groups::UserGroupInput,
        crate::user_groups::UserGroupView,
        crate::user_groups::GroupMember,
        front_panels::FrontPanel,
        front_panels::FrontPanelRequest,
        front_panels::PortGroup,
        front_panels::Connector,
        jacks::JackView,
        jacks::JackList,
        jacks::ReadJack,
        jacks::ReadJacks,
        jacks::SavedJacks,
        jacks::WallJack,
        address_use::SubnetView,
        address_use::SubnetRouter,
        address_use::DhcpUse,
        address_use::SubnetPart,
        address_use::SubnetDetails,
        address_use::AddressView,
        address_use::AddressDevice,
        address_use::NameElsewhere,
        address_use::NeedsLook,
        address_use::SubnetRequest,
        latency::LatencyPoint,
        latency::LatencyLimits,
        latency::LatencyTarget,
        latency::LatencyList,
        outside::VendorSays,
        outside::OwnCheck,
        outside::OutsideService,
        outside::FeedLink,
        outside::FeedPart,
        outside::FoundFeed,
        outside::OutsideNotes,
        outside::FeedChoice,
        outside::NewOutside,
        outside_routes::RoutePoint,
        outside_routes::RouteHistory,
        outside_routes::ShownStep,
        outside_routes::RouteFound,
        crate::outside::route::RouteStep,
        crate::outside::route::RouteChange,
        crate::outside::known::Known,
        crate::outside::verdict::Verdict,
        crate::outside::day::Piece,
        graphs::GraphValue,
        graphs::GraphLine,
        graphs::GraphSpan,
        graphs::GraphLines,
        graphs::GraphContent,
        graphs::GraphRequest,
        graphs::SavedGraph,
        crate::custom_fields::FieldView,
        crate::custom_fields::FieldInput,
        crate::custom_fields::ChoiceInput,
        crate::custom_fields::HostFieldView,
        custom_fields::HostFieldsRequest,
        parents::NamedHost,
        parents::FoundParent,
        parents::FoundParents,
        parents::ParentPair,
        parents::ParentAnswer,
        parents::Answered,
        parents::PlaceView,
        parents::PlaceRequest,
        retired::RetiredView,
        retired::RetiredList,
        retired::RetiredRequest,
        crate::on_call::OnCallView,
        crate::on_call::RotationView,
        crate::on_call::RotationInput,
        crate::on_call::DutyView,
        crate::on_call::CoverInput,
        downtimes::DowntimePage,
        downtimes::DowntimePlace,
        crate::downtime::DowntimeView,
        crate::downtime::TargetView,
        crate::downtime::TargetInput,
        crate::downtime::DowntimeRequest,
        crate::downtime::DowntimePatch,
        crate::downtime::SeriesRequest,
        crate::downtime::Repeats,
        crate::downtime::SeriesView,
        crate::downtime::NextTime,
        crate::downtime::Calendar,
        crate::downtime::CalendarEntry,
        crate::downtime::DowntimeSummary,
        downtimes::SkipRequest,
        problems::InDowntime,
        hosts::AlertsRequest,
        crate::dependencies::DependenciesView,
        crate::dependencies::DependencyView,
        crate::dependencies::DependenciesRequest,
        problems::RootProblem,
        problems::Symptoms,
        problems::SymptomView,
        crate::parents::RelativesView,
        crate::parents::RelativeView,
        crate::parents::RelativesRequest,
        push::PingAnswer,
        agents::AgentView,
        agents::AgentHost,
        agents::AgentMatch,
        agents::ApproveRequest,
        agents::ApprovedView,
        agents::UpdateRequest,
        agents::LookRequest,
        agents::LookView,
        agents::RunningProgram,
        agents::NewestFile,
        agents::UpdatesView,
        agents::InstallTokenView,
        agents::InstallTokenRequest,
        agents::NewInstallToken,
        crate::bulk::BulkEdit,
        crate::bulk::BulkResult,
        crate::bulk::HostChanges,
        crate::bulk::FieldChange,
        crate::bulk::TagChange,
        crate::bulk::LabelChange,
        crate::bulk::SettingChange,
        crate::hosts::HostView,
        crate::hosts::PauseView,
        crate::hosts::Link,
        crate::hosts::CheckMode,
        crate::hosts::HostKind,
        crate::hosts::CheckTarget,
        crate::hosts::HostState,
        setup::SetupView,
        setup::AccountRequest,
        setup::BasicsRequest,
        crate::setup::SetupStep,
        links::ResetRequest,
        links::TokenRequest,
        links::ResetLinkView,
        links::ResetFinishRequest,
        links::InvitationView,
        links::AcceptRequest,
        passkeys::RegisterFinishRequest,
        passkeys::PasskeyAddedView,
        passkeys::PasskeyFinishRequest,
        crate::accounts::passkeys::PasskeyInfo,
        crate::accounts::mfa::MfaStatus,
        crate::accounts::mfa::TotpSetup,
        audit::AuditView,
        audit::VerifyView,
        settings::SettingView,
        settings::SettingsChange,
        settings::TestMailRequest,
        users::PermissionView,
        users::RoleRequest,
        users::AccessRequest,
        users::NewUserRequest,
        users::UserRequest,
        users::NewPasswordRequest,
        users::InviteRequest,
        users::InvitedView,
        crate::roles::RoleView,
        crate::roles::UserAccessView,
        crate::roles::ScopeFolder,
        crate::roles::InvitationView,
        tokens::TokenRequest,
        tokens::NewTokenView,
        crate::api_tokens::TokenView,
        crate::access::TokenScope,
        host_groups::HostGroupRequest,
        crate::access::GrantView,
        crate::access::RoleRef,
        crate::host_groups::ConditionInput,
        crate::host_groups::ConditionView,
        crate::host_groups::HostGroupView,
        crate::host_groups::MemberView,
        crate::host_groups::GroupRef,
        rules::RuleRequest,
        rules::OrderRequest,
        crate::rules::Mode,
        crate::rules::RuleConditionInput,
        crate::rules::RuleConditionView,
        crate::rules::RuleView,
        crate::rules::RuleSetView,
        crate::rules::RuleSetSetting,
        crate::rules::RuleCheck,
        crate::rules::RuleSetExplain,
        tags::TagRequest,
        tags::GroupRequest,
        tags::ChoiceRequest,
        tags::LabelRequest,
        tags::LabelsRequest,
        crate::labels::LabelView,
        crate::labels::LabelKeyView,
        tags::GuessRef,
        tags::AcceptRequest,
        tags::AcceptedView,
        crate::tags::GroupView,
        crate::tags::ChoiceView,
        crate::tags::HostTagView,
        crate::tags::FolderTagView,
        crate::tags::SuggestionView,
        crate::tags::TagSource
    )),
    tags(
        (name = "system", description = "Server status and API description"),
        (name = "auth", description = "Signing in and out, sessions and passwords"),
        (name = "folders", description = "Folders, sites and inherited settings"),
        (name = "hosts", description = "Hosts, their state and settings overridden on a host"),
        (name = "services", description = "The checks on a host: add, edit, pause and remove"),
        (name = "system", description = "Sentinel's own health"),
        (name = "audit", description = "The audit log"),
        (name = "settings", description = "Server settings"),
        (name = "triggers", description = "Expressions over metrics that open and close problems"),
        (name = "problems", description = "Problems across hosts: find them, follow them, work on them"),
        (name = "downtimes", description = "Scheduled downtime: checks go on, nobody is told"),
        (name = "alerts", description = "Who is told of a problem, how, and every message sent"),
        (name = "ticketing", description = "Tickets at the service desk"),
        (name = "devices", description = "What a device is, read over SNMP"),
        (name = "tools", description = "Ping, path, DNS, port and certificate checks from the server, and what was run"),
        (name = "credentials", description = "Sign-ins for devices, and where they may be used"),
        (name = "own credentials", description = "Sign-ins for devices that only the person who made them sees and uses"),
        (name = "reports", description = "Reports about incidents and periods, on a schedule, as PDF and Word"),
        (name = "webhooks", description = "Problems and changes sent to other systems"),
        (name = "time-periods", description = "Named hours, such as business hours"),
        (name = "user-groups", description = "People alerts go to together"),
        (name = "mibs", description = "Files that give SNMP values their names"),
        (name = "device-profiles", description = "What is known about kinds of devices, and people's own profiles"),
        (name = "front-panels", description = "How the ports of a device model are drawn"),
        (name = "graphs", description = "Values of any hosts over time, and graphs people saved"),
        (name = "address use", description = "Subnets, and which of their addresses are in use"),
        (name = "latency", description = "Latency targets: time and loss of 20 pings a minute"),
        (name = "outside services", description = "Services of others: is it them or us?"),
        (name = "custom-fields", description = "What people write down about hosts, and reminders before a date"),
        (name = "on-call", description = "Who of a user group is on duty"),
        (name = "nagios", description = "Bring over a Nagios setup"),
        (name = "push", description = "Pings from cron jobs, backups and scripts to their push checks (no sign-in: the URL token is the credential)"),
        (name = "agents", description = "Agents on servers: install tokens, approval and revoking"),
        (name = "setup", description = "First-run setup"),
        (name = "help", description = "Your own Help articles and their pictures"),
        (name = "pending changes", description = "Changes that wait to be looked at and activated together. Send `x-sentinel-review: 1` with a change of folders, rules, tag groups, host groups, time periods, alerting or several hosts at once to have it wait; the answer is then 202 with `{\"held\": id}`. An administrator can make all of them wait."),
        (name = "configurations", description = "Copies of the configurations of network devices, what changed, and what they must have"),
        (name = "config versions", description = "Earlier versions of the configuration, going back to one, and the configuration as a file"),
        (name = "users", description = "Users, roles, site scopes and invitations"),
        (name = "tokens", description = "API tokens for scripts"),
        (name = "tags", description = "Tag groups, host and folder tags, Needs a look, labels"),
        (name = "host-groups", description = "Host groups: hosts by folder, tag, label or picked by hand"),
        (name = "rules", description = "Thresholds and settings: rules by topic, and Rule explain")
    )
)]
pub struct ApiDoc;

/// The OpenAPI document with this build's version.
pub fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = ApiDoc::openapi();
    sentinel_core::VERSION.clone_into(&mut doc.info.version);
    doc
}

/// The `/api/v2` routes (relative paths).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/openapi.json", get(openapi_json))
        .nest("/auth", auth::routes())
        .nest("/folders", folders::routes())
        .nest(
            "/hosts",
            hosts::routes()
                .merge(services::host_routes())
                .merge(triggers::host_routes())
                .merge(history::host_routes())
                .merge(whereabouts::host_routes())
                .merge(tools::host_routes())
                .nest("/several", several::routes())
                .merge(snmp_tool::host_routes())
                .merge(problems::host_routes()),
        )
        .merge(problems::csv_routes())
        .route("/overview", get(overview::read))
        .route("/overview/boxes", get(overview_boxes::read))
        .nest("/overview/pages", overview_pages::routes())
        .route("/surveillance", get(surveillance::read))
        .merge(alerts::routes())
        .nest("/ticketing", tickets::routes())
        .merge(credentials::routes())
        .merge(own_credentials::routes())
        .nest("/configs", configs::routes())
        .merge(devices::routes())
        .merge(media::routes())
        .merge(virt::routes())
        .merge(circuits::routes())
        .merge(discovery::routes())
        .merge(auto_add::routes())
        .merge(certificates::routes())
        .merge(found::routes())
        .merge(redundancy::routes())
        .merge(offers::routes())
        .merge(reports::routes())
        .merge(webhooks::routes())
        .nest(
            "/problems",
            problems::routes().merge(whereabouts::problem_routes()),
        )
        .nest("/help", help::routes())
        .nest("/acknowledge", links::acknowledge_routes())
        .nest("/time-periods", time_periods::routes())
        .nest("/user-groups", user_groups::routes())
        .nest("/snmp-checks", snmp_checks::routes())
        .nest("/tools", net_tools::routes())
        .nest("/mibs", mibs::routes())
        .nest("/device-profiles", device_profiles::routes())
        .nest("/front-panels", front_panels::routes())
        .nest("/find", find::routes())
        .nest("/graphs", graphs::routes())
        .nest("/address-use", address_use::routes())
        .nest("/wall-jacks", jacks::routes())
        .nest("/latency", latency::routes())
        .nest("/outside", outside::routes())
        .nest("/maps", maps::routes())
        .nest("/custom-fields", custom_fields::routes())
        .nest("/on-call", on_call::routes())
        .nest("/downtimes", downtimes::routes())
        .nest("/comments", problems::comment_routes())
        .nest("/services", services::routes())
        .nest("/triggers", triggers::routes())
        .nest("/system", system::routes().merge(parents::place_routes()))
        .nest("/parents", parents::routes())
        .nest("/backups", backups::routes())
        .nest("/audit", audit::routes())
        .nest("/assistants", assistants::routes())
        .nest("/settings", settings::routes())
        .nest("/push", push::routes())
        .merge(agent::routes())
        .merge(agents::routes())
        .nest("/setup", setup::routes())
        .nest("/live", live::routes())
        .nest("/nagios", nagios::routes())
        .nest("/status", status::routes())
        .nest("/views", views::routes())
        .nest("/config-versions", versions::routes())
        .nest("/pending-changes", changes::routes())
        .nest("/users", users::user_routes())
        .nest("/roles", users::role_routes())
        .nest("/permissions", users::permission_routes())
        .nest("/tokens", tokens::routes())
        .nest("/tags", tags::routes())
        .nest("/host-groups", host_groups::routes())
        .nest("/rule-sets", rules::set_routes())
        .nest("/rules", rules::rule_routes())
        .nest("/labels", tags::label_routes())
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

/// The whole application: API, liveness check and web UI. Layers, from
/// the outside in: client info (trusted proxies), security headers,
/// request id and logging, CSRF defense.
pub fn app(state: AppState) -> Router {
    Router::new()
        // Liveness for container health checks: no database, always fast.
        .route("/health", get(liveness))
        .route("/install.sh", get(crate::agents::install::linux))
        .route("/install.ps1", get(crate::agents::install::windows))
        .nest("/api/v2", routes())
        .merge(mcp::routes())
        .merge(oauth::routes(&state))
        .fallback(crate::web::serve)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security::csrf_layer,
        ))
        .layer(middleware::from_fn(request::middleware))
        .layer(middleware::from_fn(security::headers_layer))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security::client_info_layer,
        ))
        .with_state(state)
}

async fn liveness() -> Json<Health> {
    Json(Health::ok())
}

/// Server health, including the database.
#[utoipa::path(
    get,
    path = "/api/v2/health",
    tag = "system",
    responses(
        (status = 200, description = "`ok`, or `degraded` when the database does not answer", body = Health),
    )
)]
async fn health(State(state): State<AppState>) -> Json<Health> {
    let db_ok = tokio::time::timeout(Duration::from_secs(2), state.store.ping())
        .await
        .is_ok_and(|r| r.is_ok());
    let mut h = Health::ok();
    if !db_ok {
        h.state = HealthState::Degraded;
    }
    Json(h)
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi())
}

async fn not_found() -> ApiError {
    ApiError::NotFound("There is no such API endpoint.".to_owned())
}

async fn method_not_allowed() -> ApiError {
    ApiError::MethodNotAllowed
}
/// The column a list is sorted by, when one is asked for, and whether from
/// the end.
fn sorting<'a>(
    sort: Option<&'a str>,
    dir: Option<&str>,
    known: &[&str],
) -> Result<(Option<&'a str>, bool), ApiError> {
    let sort = sort.filter(|s| !s.is_empty());
    if sort.is_some_and(|s| !known.contains(&s)) {
        return Err(ApiError::BadRequest(format!(
            "sort must be one of {}.",
            known.join(", ")
        )));
    }
    match dir {
        None | Some("" | "asc") => Ok((sort, false)),
        Some("desc") => Ok((sort, true)),
        Some(_) => Err(ApiError::BadRequest("dir must be asc or desc.".to_owned())),
    }
}
