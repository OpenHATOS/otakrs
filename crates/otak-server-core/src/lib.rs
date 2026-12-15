#![doc = include_str!("../README.md")]

pub mod ca;
pub mod config;
pub mod enroll;
pub mod marti;
pub mod otak_api;
pub mod router;
pub mod store;
pub mod web_auth;

pub use ca::ServerCa;
pub use config::ServerConfig;
pub use enroll::{EnrollmentServiceConfig, enrollment_router};
pub use marti::{
    ApiResponse, ClientEndpointDto, FileshareAnnouncement, GroupDto, MartiServiceConfig,
    MartiState, ServerVersionConfig, ServerVersionInfo, SubscriptionLiteDto, fileshare_event,
    marti_router, sha256_hex,
};
pub use otak_api::{OtakApiConfig, otak_api_router};
pub use router::{CotRouter, RouteReport, RouterConfig, SlowClientPolicy};
pub use store::{
    CoreError, EVENTS_TABLE, Group, GroupDirection, IDS_TABLE, SCHEMA_VERSION, ServerStore,
    StoredEvent, User,
};
pub use web_auth::{
    TokenClaims, TokenResponse, WebAuthConfig, sign_jwt, verify_jwt, web_auth_router,
};
