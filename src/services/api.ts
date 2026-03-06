import { tauriInvoke } from './ipc';
import type {
  ContentItem,
  ContentDetail,
  Category,
  Tab,
  ChapterContent,
  PlayInfo,
  ArticleContent,
  HistoryItem,
} from '@/types/content';
import type { Rule, RuleSummary } from '@/types/rule';

// === Proxy ===

let _proxyPort: number | null = null;

export async function getProxyPort(): Promise<number> {
  if (_proxyPort !== null) return _proxyPort;
  _proxyPort = await tauriInvoke<number>('get_proxy_port');
  return _proxyPort;
}

export function buildProxyUrl(targetUrl: string, sourceId: string, proxyPort: number): string {
  return `http://127.0.0.1:${proxyPort}/proxy?url=${encodeURIComponent(targetUrl)}&source_id=${encodeURIComponent(sourceId)}`;
}

// === Browse ===

export function listContent(sourceId: string, category?: string, tab?: string, page?: number) {
  return tauriInvoke<ContentItem[]>('list_content', {
    sourceId,
    category,
    tab,
    page,
  });
}

export function getCategories(sourceId: string) {
  return tauriInvoke<Category[]>('get_categories', { sourceId });
}

export function getTabs(sourceId: string) {
  return tauriInvoke<Tab[]>('get_tabs', { sourceId });
}

// === Detail ===

export function getDetail(sourceId: string, url: string) {
  return tauriInvoke<ContentDetail>('get_detail', { sourceId, url });
}

// === Reader ===

export function getChapter(sourceId: string, chapterUrl: string) {
  return tauriInvoke<ChapterContent>('get_chapter', {
    sourceId,
    chapterUrl,
  });
}

export function getVideoUrl(sourceId: string, episodeUrl: string) {
  return tauriInvoke<PlayInfo>('get_video_url', {
    sourceId,
    episodeUrl,
  });
}

export function getImages(sourceId: string, chapterUrl: string) {
  return tauriInvoke<string[]>('get_images', {
    sourceId,
    chapterUrl,
  });
}

export function getArticleContent(sourceId: string, url: string) {
  return tauriInvoke<ArticleContent>('get_article_content', {
    sourceId,
    url,
  });
}

export function getTrackUrl(sourceId: string, trackUrl: string) {
  return tauriInvoke<PlayInfo>('get_track_url', {
    sourceId,
    trackUrl,
  });
}

// === Search ===

export function search(keyword: string, sourceIds?: string[]) {
  return tauriInvoke<ContentItem[]>('search', {
    keyword,
    sourceIds,
  });
}

// === Bookshelf & History ===

export function listBookshelf(typeFilter?: string, originFormat?: string, sortBy?: string, page?: number, limit?: number) {
  return tauriInvoke<ContentItem[]>('list_bookshelf', { typeFilter, originFormat, sortBy, page, limit });
}

export function addToBookshelf(contentItem: ContentItem) {
  return tauriInvoke<void>('add_to_bookshelf', { contentItem });
}

export function removeFromBookshelf(ids: string[]) {
  return tauriInvoke<void>('remove_from_bookshelf', { ids });
}

export function clearBookshelf() {
  return tauriInvoke<void>('clear_bookshelf');
}

export function listHistory(page?: number, limit?: number, keyword?: string, originFormat?: string, contentType?: string) {
  return tauriInvoke<HistoryItem[]>('list_history', { page, limit, keyword, originFormat, contentType });
}

export function clearHistory() {
  return tauriInvoke<void>('clear_history');
}

export function deleteHistoryItems(ids: number[]) {
  return tauriInvoke<void>('delete_history_items', { ids });
}

export function saveProgress(contentId: string, sourceId: string, contentType: string, progress: unknown) {
  return tauriInvoke<void>('save_progress', {
    contentId,
    sourceId,
    contentType,
    progress,
  });
}

export function getProgress(contentId: string) {
  return tauriInvoke<unknown>('get_progress', { contentId });
}

// === Rule IDE ===

export interface FetchPageResult {
  body: string;
  status: number;
  content_type: string | null;
  final_url: string;
}

export interface TestExtractionResult {
  success: boolean;
  group: string;
  data: unknown;
  error: string | null;
}

export function fetchPage(url: string, method?: string, headers?: Record<string, string>, userAgent?: string, timeout?: number) {
  return tauriInvoke<FetchPageResult>('fetch_page', { url, method, headers, userAgent, timeout });
}

export function testExtraction(url: string, ruleJson: string, group: string) {
  return tauriInvoke<TestExtractionResult>('test_extraction', { url, ruleJson, group });
}

// === Rule Management ===

export function listRules(contentType?: string) {
  return tauriInvoke<RuleSummary[]>('list_rules', { contentType });
}

export function getRule(id: string) {
  return tauriInvoke<Rule>('get_rule', { id });
}

export function createRule(ruleJson: string) {
  return tauriInvoke<Rule>('create_rule', { ruleJson });
}

export function updateRule(id: string, ruleJson: string) {
  return tauriInvoke<Rule>('update_rule', { id, ruleJson });
}

export function deleteRules(ids: string[]) {
  return tauriInvoke<void>('delete_rules', { ids });
}

export interface ImportResultPayload {
  success_count: number;
  skipped_count: number;
  warnings: string[];
  skipped_dedup: { name: string; existing_name: string }[];
}

export function importRules(jsonStr: string) {
  return tauriInvoke<ImportResultPayload>('import_rules', { jsonStr });
}

export function importRulesFromFile(filePath: string) {
  return tauriInvoke<ImportResultPayload>('import_rules_from_file', { filePath });
}

export function importRulesFromUrl(url: string, formatHint?: string, password?: string) {
  return tauriInvoke<ImportResultPayload>('import_rules_from_url', { url, formatHint, password });
}

export function exportRules(ids: string[]) {
  return tauriInvoke<string>('export_rules', { ids });
}

export function exportRulesToFile(ids: string[], path: string) {
  return tauriInvoke<void>('export_rules_to_file', { ids, path });
}

export function toggleRuleEnabled(id: string, enabled: boolean) {
  return tauriInvoke<void>('toggle_rule_enabled', { id, enabled });
}

// === Rule Dedup & Health ===

import type { DuplicateGroup } from '@/types/rule';

export function findDuplicateRules() {
  return tauriInvoke<DuplicateGroup[]>('find_duplicate_rules');
}

export function resolveDuplicates(keepId: string, deleteIds: string[]) {
  return tauriInvoke<number>('resolve_duplicates', { keepId, deleteIds });
}

export function checkRulesHealth(ruleIds: string[] = []) {
  return tauriInvoke<number>('check_rules_health', { ruleIds });
}

// === Subscriptions ===

import type { Subscription } from '@/types/subscription';

export function listSubscriptions() {
  return tauriInvoke<Subscription[]>('list_subscriptions');
}

export function addSubscription(url: string, name?: string, format?: string) {
  return tauriInvoke<Subscription>('add_subscription', { url, name, format });
}

export function removeSubscription(id: string) {
  return tauriInvoke<void>('remove_subscription', { id });
}

export function refreshSubscription(id: string, url: string, format?: string) {
  return tauriInvoke<number>('refresh_subscription', { id, url, format });
}

export function refreshAllSubscriptions() {
  return tauriInvoke<{ refreshed: number; failed: number }>('refresh_all_subscriptions');
}

// === Settings & Data ===

export interface CacheStats {
  count: number;
  size_bytes: number;
}

export function getCacheStats() {
  return tauriInvoke<CacheStats>('get_cache_stats');
}

export function listSearchHistory(limit?: number) {
  return tauriInvoke<string[]>('list_search_history', { limit });
}

export function clearContentCache() {
  return tauriInvoke<void>('clear_content_cache');
}

export function clearSearchHistory() {
  return tauriInvoke<void>('clear_search_history');
}

export function clearBrowseHistory() {
  return tauriInvoke<void>('clear_browse_history');
}

// === Backup ===

export function createLocalBackup(outputPath: string) {
  return tauriInvoke<string>('create_local_backup', { outputPath });
}

export interface RestoreResult {
  restored_rules: number;
  restored_bookshelf: number;
  restored_progress: number;
  restored_history: number;
}

export function restoreLocalBackup(backupPath: string) {
  return tauriInvoke<RestoreResult>('restore_local_backup', { backupPath });
}

// === WebDAV ===

export interface RemoteFile {
  name: string;
  size: number;
  modified: string;
  is_directory: boolean;
}

export function webdavTestConnection(url: string, username: string, password: string) {
  return tauriInvoke<boolean>('webdav_test_connection', { url, username, password });
}

export function webdavBackup(url: string, username: string, password: string, remoteDir: string) {
  return tauriInvoke<string>('webdav_backup', { url, username, password, remoteDir });
}

export function webdavListBackups(url: string, username: string, password: string, remoteDir: string) {
  return tauriInvoke<RemoteFile[]>('webdav_list_backups', { url, username, password, remoteDir });
}

export function webdavRestore(url: string, username: string, password: string, remotePath: string) {
  return tauriInvoke<RestoreResult>('webdav_restore', { url, username, password, remotePath });
}
