//! `pre-push` Hook 的真实 Git 集成测试（仅 Unix）。
//!
//! 每个测试都在 `tempfile` 临时目录里创建「工作仓库 + 本地 bare remote」，
//! 安装只属于该临时仓库的 Hook，然后真实执行 `git push`。
//! 不访问网络、不读取用户全局/系统 Git 配置，也不碰日常仓库；
//! 断言「被拒绝」时同时确认远端 ref 未变化，而不只看退出码。
#![cfg(unix)]

mod basic;
mod boundaries;
mod common;
mod timing;
