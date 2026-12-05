//! 各模块共用的外部导入。
//!
//! 集中在这里，子模块只需 `use crate::prelude::*;`，避免每个文件重复一长串 use；
//! 同时保证所有模块看到的 `gitguard-*` 类型口径一致。

pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::sync::mpsc::{self, RecvTimeoutError};
pub(crate) use std::sync::{Arc, Mutex, MutexGuard};
pub(crate) use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) use gitguard_audit::{
    ConfigAuditAction, ConfigAuditEvent, IdentityAuditAction, IdentityAuditEvent,
};
pub(crate) use gitguard_config::{
    AppConfig, BindingMode, BranchRuleConfig, HookStatus, IdentityConfig, IdentityStatus,
    RemoteRecord,
};
pub(crate) use gitguard_core::{
    CommitInfo, ConfirmationDecision, Decision, GitGuardError, PushConfirmationRequest,
    PushConfirmationResponse, Result,
};
pub(crate) use gitguard_ipc::{IpcHandler, IpcServer};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType};
pub(crate) use uuid::Uuid;

pub(crate) use crate::warn_line;
