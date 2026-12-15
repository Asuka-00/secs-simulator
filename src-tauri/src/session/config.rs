//! Per-session connection configuration DTO.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Host,
    Equipment,
}

pub const DEFAULT_HSMS_PORT: u16 = 5001;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionMode {
    Active,
    Passive,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Protocol {
    #[default]
    HsmsSs,
    Secs1Tcp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClockType {
    A12,
    A16,
}

fn default_t1() -> f32 {
    0.5
}
fn default_t2() -> f32 {
    10.0
}
fn default_t4() -> f32 {
    45.0
}
fn default_secs1_retry() -> i32 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfig {
    pub name: String,
    #[serde(default)]
    pub protocol: Protocol,
    pub role: Role,
    pub mode: ConnectionMode,
    pub ip: String,
    pub port: u16,
    pub session_id: i32,
    #[serde(default = "default_t1")]
    pub t1: f32,
    #[serde(default = "default_t2")]
    pub t2: f32,
    pub t3: f32,
    #[serde(default = "default_t4")]
    pub t4: f32,
    pub t5: f32,
    pub t6: f32,
    pub t7: f32,
    pub t8: f32,
    #[serde(default = "default_secs1_retry")]
    pub secs1_retry: i32,
    #[serde(default)]
    pub secs1_master: bool,
    pub linktest_enabled: bool,
    pub linktest_seconds: f32,
    pub rebind_if_passive: bool,
    #[serde(default)]
    pub ar_delay_ms: u64,
    pub mdln: String,
    pub softrev: String,
    pub clock_type: ClockType,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            name: "Session".into(),
            protocol: Protocol::HsmsSs,
            role: Role::Equipment,
            mode: ConnectionMode::Passive,
            ip: "127.0.0.1".into(),
            port: DEFAULT_HSMS_PORT,
            session_id: 0,
            t1: default_t1(),
            t2: default_t2(),
            t3: 45.0,
            t4: default_t4(),
            t5: 10.0,
            t6: 5.0,
            t7: 10.0,
            t8: 5.0,
            secs1_retry: default_secs1_retry(),
            secs1_master: false,
            linktest_enabled: false,
            linktest_seconds: 30.0,
            rebind_if_passive: true,
            ar_delay_ms: 0,
            mdln: "SECS-SIM".into(),
            softrev: "1.5.0".into(),
            clock_type: ClockType::A16,
        }
    }
}
