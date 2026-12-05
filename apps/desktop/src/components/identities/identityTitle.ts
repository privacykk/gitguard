/**
 * 身份在界面上的可读名字：优先展示名，其次 Git 用户名。
 *
 * 列表行、接管绑定面板与「当前默认身份」都按同一个规则取名字，
 * 否则同一个身份会在页面上出现两种称呼。
 */
import type { Identity } from "../../api";

export function identityTitle(identity: Identity): string {
  return identity.label || identity.name;
}