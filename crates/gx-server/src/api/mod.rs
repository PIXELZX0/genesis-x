pub mod agents;
pub mod approvals;
pub mod artifacts;
pub mod attachments;
pub mod auth;
pub mod automation;
pub mod buckets;
pub mod channels;
pub mod chat;
pub mod devices;
pub mod evals;
pub mod extension;
pub mod keys;
pub mod looks;
pub mod mail;
pub mod mail_hosts;
pub mod mcp;
pub mod model_rules;
pub mod nodes;
pub mod orgs;
pub mod passkeys;
pub mod plugins;
pub mod providers;
pub mod rooms;
pub mod sessions;
pub mod skills;
pub mod speech;
pub mod system;
pub mod transfers;
pub mod unlock;
pub mod vault;
pub mod vms;
pub mod widgets;

use crate::state::AppState;
use axum::{
    routing::{any, delete, get, post, put},
    Router,
};

pub fn router() -> Router<AppState> {
    Router::new()
        // Accounts
        .route("/api/auth/register", post(auth::register))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/me", get(auth::me))
        .route("/api/auth/options", get(auth::options))
        .route("/api/auth/invite", get(auth::invite_info))
        .route("/api/auth/password/forgot", post(auth::forgot))
        .route("/api/auth/password/reset", post(auth::reset))
        .route("/api/auth/passkey/login/begin", post(passkeys::login_begin))
        .route("/api/auth/passkey/login/finish", post(passkeys::login_finish))
        .route("/api/auth/passkeys", get(passkeys::list))
        .route("/api/auth/passkeys/register/begin", post(passkeys::register_begin))
        .route("/api/auth/passkeys/register/finish", post(passkeys::register_finish))
        .route("/api/auth/passkeys/{id}", axum::routing::patch(passkeys::rename).delete(passkeys::delete))
        // The iOS app's sign-in page (/app-auth) and the code the app trades for a session
        .route("/api/auth/device-session", post(auth::device_session))
        .route("/api/auth/app-code", post(unlock::app_code))
        .route("/api/auth/app-code/session", post(unlock::app_session))
        // The browser extension's sign-in (/connect-browser)
        .route("/api/auth/extension-code", post(extension::code))
        .route("/api/auth/extension-code/session", post(extension::session))
        .route("/.well-known/apple-app-site-association", get(unlock::apple_app_site_association))
        // Organizations, members, teams
        .route("/api/orgs", get(orgs::list).post(orgs::create))
        .route("/api/orgs/{org}", axum::routing::patch(orgs::rename))
        .route("/api/orgs/{org}/overview", get(orgs::overview))
        .route("/api/orgs/{org}/audit", get(orgs::audit_log))
        .route("/api/orgs/{org}/sessions", get(orgs::sessions))
        .route("/api/orgs/{org}/members", get(orgs::members).post(orgs::add_member))
        .route("/api/orgs/{org}/members/{user}", put(orgs::set_role).delete(orgs::remove_member))
        .route("/api/orgs/{org}/invites", get(orgs::invites))
        .route("/api/orgs/{org}/invites/{id}", delete(orgs::delete_invite))
        .route("/api/orgs/{org}/teams", get(orgs::teams).post(orgs::create_team))
        .route("/api/orgs/{org}/teams/{team}", axum::routing::patch(orgs::update_team).delete(orgs::delete_team))
        .route(
            "/api/orgs/{org}/teams/{team}/members/{user}",
            put(orgs::set_team_member).delete(orgs::remove_team_member),
        )
        // Chat between people
        .route("/api/orgs/{org}/rooms", get(rooms::list).post(rooms::create))
        .route("/api/orgs/{org}/rooms/events", get(rooms::events))
        // The app on people's iPhones and iPads, and the browser extension: what agents may use there
        .route("/api/orgs/{org}/devices", get(devices::list))
        .route("/api/orgs/{org}/devices/connect", get(devices::connect))
        .route("/api/rooms/{id}", get(rooms::get).patch(rooms::update))
        .route("/api/rooms/{id}/messages", post(rooms::send))
        .route("/api/rooms/{id}/read", post(rooms::read))
        .route("/api/rooms/{id}/members", post(rooms::add_members))
        .route("/api/rooms/{id}/members/me", delete(rooms::leave))
        .route("/api/rooms/{id}/agents", post(rooms::add_agents))
        .route("/api/rooms/{id}/agents/{agent}", delete(rooms::remove_agent))
        // Providers
        .route("/api/orgs/{org}/providers", get(providers::list).post(providers::create))
        .route("/api/orgs/{org}/plugin-providers", get(providers::plugin_types))
        .route("/api/orgs/{org}/providers/usage", get(providers::usage))
        .route("/api/orgs/{org}/embedding", get(providers::get_embedding).put(providers::set_embedding))
        .route("/api/providers/{id}/suggested-models", get(speech::provider_models))
        .route("/api/orgs/{org}/speech", get(speech::get_config).put(speech::set_config))
        .route(
            "/api/orgs/{org}/speech/transcribe",
            post(speech::transcribe).layer(axum::extract::DefaultBodyLimit::max(gx_llm::MAX_AUDIO_BYTES + (1 << 20))),
        )
        .route("/api/orgs/{org}/speech/live", get(speech::live))
        .route("/api/orgs/{org}/speech/voice", axum::routing::put(speech::set_voice))
        .route("/api/orgs/{org}/speech/synthesize", post(speech::synthesize))
        .route("/api/orgs/{org}/providers/chatgpt/device", post(providers::chatgpt_device_start))
        .route("/api/orgs/{org}/providers/chatgpt/device/poll", post(providers::chatgpt_device_poll))
        .route("/api/providers/{id}", axum::routing::patch(providers::update).delete(providers::delete))
        .route("/api/providers/{id}/test", post(providers::test))
        .route("/api/orgs/{org}/model-rules", get(model_rules::list).post(model_rules::create))
        .route("/api/orgs/{org}/model-rules/try-router", post(model_rules::try_router))
        .route("/api/model-rules/{id}", put(model_rules::update).delete(model_rules::delete))
        // Plugin repositories
        .route("/api/orgs/{org}/plugin-repos", get(plugins::list_repos).post(plugins::add_repo))
        .route("/api/plugin-repos/{id}", delete(plugins::delete_repo))
        .route("/api/plugin-repos/{id}/sync", post(plugins::sync_repo))
        .route("/api/orgs/{org}/plugins", get(plugins::org_list).post(plugins::org_install))
        .route("/api/org-plugins/{pid}", axum::routing::patch(plugins::org_update).delete(plugins::org_remove))
        .route("/api/org-plugins/{pid}/update", post(plugins::org_upgrade))
        // The APIs plugins add
        .route("/api/orgs/{org}/plugin-api/{plugin}", any(crate::plugin_api::serve))
        .route("/api/orgs/{org}/plugin-api/{plugin}/", any(crate::plugin_api::serve))
        .route("/api/orgs/{org}/plugin-api/{plugin}/{*path}", any(crate::plugin_api::serve))
        // Mail servers (agents send email through them)
        .route("/api/orgs/{org}/mail-servers", get(mail::list).post(mail::create))
        .route("/api/mail-servers/{id}", axum::routing::patch(mail::update).delete(mail::delete))
        .route("/api/mail-servers/{id}/test", post(mail::test))
        .route("/api/mail-servers/{id}/test-reading", post(mail::test_reading))
        // Mail hosts (Mailcow, Mailu): Genesis X creates mailboxes, each one a mail server
        .route("/api/orgs/{org}/mail-hosts", get(mail_hosts::list).post(mail_hosts::create))
        .route("/api/mail-hosts/{id}", axum::routing::patch(mail_hosts::update).delete(mail_hosts::delete))
        .route("/api/mail-hosts/{id}/domains", get(mail_hosts::domains))
        .route("/api/mail-hosts/{id}/mailboxes", post(mail_hosts::create_mailbox))
        // S3 buckets: storage agents share
        .route("/api/orgs/{org}/buckets", get(buckets::list).post(buckets::create))
        .route("/api/orgs/{org}/bucket-files", get(buckets::recent))
        .route("/api/buckets/{id}", axum::routing::patch(buckets::update).delete(buckets::delete))
        .route("/api/buckets/{id}/test", post(buckets::test))
        .route("/api/buckets/{id}/objects", get(buckets::objects))
        .route("/api/agents/{id}/buckets", get(buckets::agent_buckets).put(buckets::put_agent_buckets))
        // The vault: logins, passkeys and API keys that agents use without reading them.
        // People open it with their password or a passkey first.
        .route("/api/vault/lock", get(unlock::status).post(unlock::lock))
        .route("/api/vault/unlock", post(unlock::with_password))
        .route("/api/vault/unlock/passkey/begin", post(unlock::passkey_begin))
        .route("/api/vault/unlock/passkey/finish", post(unlock::passkey_finish))
        .route("/api/vault/unlock/code", post(unlock::with_code))
        .route("/api/orgs/{org}/vault", get(vault::list).post(vault::create))
        .route("/api/orgs/{org}/vault/passkeys", post(vault::register_passkey))
        .route("/api/vault/{id}", get(vault::get).patch(vault::update).delete(vault::delete))
        .route("/api/vault/{id}/reveal", post(vault::reveal))
        .route("/api/vault/{id}/agents", put(vault::put_agents))
        .route("/api/vault/{id}/passkeys/{pid}", delete(vault::delete_passkey))
        .route("/api/vault-passkeys/{pid}/assert", post(vault::assert_passkey))
        .route("/api/agents/{id}/vault", get(vault::agent_items).put(vault::put_agent_items))
        // API keys
        .route("/api/orgs/{org}/keys", get(keys::list).post(keys::create))
        .route("/api/keys/{id}", delete(keys::delete))
        // VMs
        .route("/api/orgs/{org}/vms", get(vms::list).post(vms::create))
        .route("/api/vms/{id}", get(vms::get).delete(vms::delete))
        .route("/api/vms/{id}/power", post(vms::power))
        .route("/api/vms/{id}/files", get(vms::list_files))
        .route("/api/vms/{id}/files/content", get(vms::read_file))
        .route("/api/vms/{id}/transfers", post(transfers::start))
        .route("/api/transfers/{id}", get(transfers::get))
        .route("/api/vms/{id}/terminal", get(vms::terminal))
        .route("/api/vms/{id}/vnc", get(vms::vnc))
        .route("/api/vms/{id}/agents", put(vms::set_agents))
        // Agents
        .route("/api/orgs/{org}/agents", get(agents::list).post(agents::create))
        .route("/api/agents/{id}", get(agents::get).patch(agents::update).delete(agents::delete))
        .route("/api/agents/{id}/vms", put(agents::set_vms))
        .route("/api/agents/{id}/mcp", get(agents::list_mcp).post(agents::add_mcp))
        .route("/api/agents/{id}/mcp/test", post(mcp::test))
        .route("/api/agents/{id}/mcp/oauth", post(mcp::oauth_start))
        .route("/api/agents/{id}/mcp/{mid}/test", post(mcp::test_saved))
        // The OAuth sign-in's way back, its finish for the iOS app, and the client
        // ID metadata document authorization servers fetch
        .route("/api/mcp/oauth/callback", get(mcp::oauth_callback))
        .route("/api/mcp/oauth/finish", post(mcp::oauth_finish))
        .route("/api/mcp/oauth/client", get(mcp::client_document))
        .route("/api/agents/{id}/hooks", get(agents::list_hooks).post(agents::add_hook))
        .route("/api/agents/{id}/channels", get(channels::list).post(channels::create))
        .route("/api/agents/{id}/memory-suggestions", get(agents::memory_suggestions))
        .route("/api/agents/{id}/evals", get(evals::list).post(evals::create))
        .route("/api/agents/{id}/export", get(evals::export))
        .route("/api/evals/{sid}", axum::routing::put(evals::update).delete(evals::delete))
        .route("/api/evals/{sid}/runs", get(evals::runs).post(evals::start))
        .route("/api/eval-runs/{rid}", get(evals::run))
        .route("/api/eval-runs/{rid}/cancel", post(evals::cancel))
        .route("/api/agents/{id}/memory-suggestions/{sid}", post(agents::decide_suggestion))
        .route("/api/agents/{id}/channels/{cid}", axum::routing::patch(channels::update).delete(channels::delete))
        .route("/api/agents/{id}/channels/{cid}/allow", post(channels::allow))
        .route("/api/agents/{id}/channels/{cid}/dismiss", post(channels::dismiss))
        .route("/api/channels/{id}/slack", post(crate::channels::slack::events))
        .route("/api/channels/{id}/assign", post(channels::assign))
        .route("/api/channels/{id}", axum::routing::patch(channels::account_update).delete(channels::account_delete))
        .route("/api/channels/{id}/allow", post(channels::account_allow))
        .route("/api/channels/{id}/dismiss", post(channels::account_dismiss))
        .route("/api/orgs/{org}/channels", get(channels::org_list).post(channels::org_create))
        .route("/api/agents/{id}/hooks/{hid}", axum::routing::patch(agents::update_hook).delete(agents::delete_hook))
        .route("/api/agents/{id}/hooks/{hid}/rotate", post(agents::rotate_hook))
        .route("/api/agents/{id}/hooks/{hid}/test", post(agents::test_hook))
        .route("/api/agents/{id}/mcp/{mid}", delete(agents::delete_mcp))
        .route("/api/agents/{id}/plugins", get(plugins::list).post(plugins::install))
        .route("/api/agents/{id}/plugins/{pid}", axum::routing::patch(plugins::update).delete(plugins::remove))
        .route("/api/agents/{id}/plugins/{pid}/update", post(plugins::upgrade))
        .route("/api/agents/{id}/memories", get(agents::list_memories))
        .route("/api/agents/{id}/long-term-memory", get(agents::get_long_term_memory).put(agents::set_long_term_memory))
        .route("/api/agents/{id}/memories/{name}", delete(agents::delete_memory))
        .route("/api/agents/{id}/sessions", get(agents::list_sessions).post(agents::create_session))
        .route("/api/agents/{id}/chat", post(chat::open))
        .route("/api/agents/{id}/thread", get(chat::thread))
        .route("/api/forward", post(chat::forward))
        .route("/api/agents/{id}/tasks", post(agents::create_task))
        .route("/api/agents/{id}/schedules", post(automation::create_schedule))
        .route("/api/agents/{id}/webhooks", post(automation::create_webhook))
        // Sessions
        .route("/api/sessions/{id}", get(sessions::get).delete(sessions::delete))
        .route("/api/sessions/{id}/messages", post(sessions::send))
        // Uploads stream into storage and keep to their own limit (attachments::max_size).
        .route(
            "/api/sessions/{id}/attachments",
            post(attachments::upload).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/api/system/files", get(attachments::get_limits).put(attachments::put_limits))
        .route("/api/system/signup", get(auth::get_signup).put(auth::put_signup))
        .route("/api/attachments/{id}", get(attachments::download))
        .route("/api/sessions/{id}/cancel", post(sessions::cancel))
        .route("/api/sessions/{id}/interrupt", post(sessions::interrupt))
        .route("/api/sessions/{id}/fork", post(sessions::fork))
        .route("/api/vms/{id}/snapshots", get(vms::list_snapshots).post(vms::take_snapshot))
        .route("/api/vms/{id}/snapshots/{sid}", axum::routing::delete(vms::delete_snapshot))
        .route("/api/vms/{id}/snapshots/{sid}/restore", post(vms::restore_snapshot))
        .route("/api/sessions/{id}/events", get(sessions::events))
        // Artifacts agents make, and their public links
        .route("/api/orgs/{org}/artifacts", get(artifacts::list))
        .route("/api/sessions/{id}/artifacts", get(artifacts::for_session))
        .route("/api/artifacts/{id}", get(artifacts::get).delete(artifacts::delete))
        .route("/api/artifacts/{id}/versions/{v}", get(artifacts::get_version))
        .route("/api/artifacts/{id}/document", get(artifacts::document))
        .route("/api/artifacts/{id}/download", get(artifacts::download))
        .route("/api/artifacts/{id}/share", put(artifacts::set_share))
        .route("/s/{token}", get(artifacts::public_page))
        .route("/s/{token}/document", get(artifacts::public_document))
        .route("/s/{token}/download", get(artifacts::public_download))
        // Approvals
        // Widgets: the custom ones agents made for the signed-in person, and what the
        // app's built-in widgets show
        .route("/api/orgs/{org}/widgets", get(widgets::list))
        .route("/api/orgs/{org}/widgets/home", get(widgets::home))
        .route("/api/widgets/{id}", get(widgets::get).patch(widgets::update).delete(widgets::delete))
        .route("/api/widgets/{id}/refresh", post(widgets::refresh))
        .route("/api/orgs/{org}/widget-components", get(widgets::component_list))
        .route("/api/widget-components/{id}", get(widgets::component_get).delete(widgets::component_delete))
        .route("/api/orgs/{org}/approvals", get(approvals::list))
        .route("/api/approvals/{id}", post(approvals::decide))
        .route("/api/approvals/{id}/secret", post(approvals::answer_secret))
        .route("/api/approvals/{id}/vnc", get(approvals::takeover_vnc))
        .route("/api/orgs/{org}/skills", get(skills::list).post(skills::create))
        .route("/api/skills/{id}", get(skills::get).patch(skills::update).delete(skills::delete))
        .route("/api/skills/{id}/publish", post(skills::publish))
        .route("/api/skills/{id}/discard", post(skills::discard))
        .route("/api/skills/{id}/export", get(skills::export))
        // How the panel looks: themes, what plugins add to it, and dashboards
        .route("/api/orgs/{org}/look", get(looks::get).put(looks::choose))
        .route("/api/orgs/{org}/themes", get(looks::list).post(looks::create))
        .route("/api/orgs/{org}/themes/check", post(looks::check))
        .route("/api/themes/{id}", get(looks::get_own).put(looks::update).delete(looks::delete))
        .route("/api/orgs/{org}/dashboard", get(looks::get_dashboard).put(looks::put_dashboard))
        .route("/api/plugin-files/{plugin}/{digest}/{*path}", get(looks::file))
        // Automation
        .route("/api/orgs/{org}/automation", get(automation::org_schedules))
        .route(
            "/api/schedules/{id}",
            axum::routing::patch(automation::update_schedule).delete(automation::delete_schedule),
        )
        .route("/api/schedules/{id}/run", post(automation::run_schedule_now))
        .route("/api/webhooks/{id}", delete(automation::delete_webhook))
        .route("/hooks/{id}", post(automation::receive))
        // Nodes
        .route("/api/nodes", get(nodes::list).post(nodes::create))
        .route("/api/nodes/update", post(system::request_all_nodes))
        .route("/api/nodes/{id}", axum::routing::patch(nodes::rename).delete(nodes::delete))
        .route("/api/nodes/{id}/update", post(system::request_node))
        .route("/api/system/updates", get(system::get).post(system::request))
        .route("/api/system/email", get(mail::get_system).put(mail::put_system).delete(mail::delete_system))
        .route("/api/system/email/test", post(mail::test_system))
        .route("/api/node/connect", get(nodes::connect))
        .route("/api/healthz", get(|| async { "ok" }))
}
