export interface Rule {
  id: string;
  source: RuleSource;
  fetch: FetchConfig;
  auth?: AuthConfig;
  extraction: ExtractionRuleSet;
  search?: SearchConfig;
  pagination?: PaginationConfig;
  script?: ScriptConfig;
}

export interface RuleSource {
  name: string;
  base_url: string;
  content_type: string;
  icon?: string;
  description?: string;
  group?: string;
  enabled?: boolean;
  origin_format?: string;
  categories?: string[];
  tabs?: { id: string; name: string }[];
}

export interface FetchConfig {
  method: string;
  headers?: Record<string, string>;
  user_agent?: string;
  encoding?: string;
  timeout?: number;
  cookies?: string;
}

export interface AuthConfig {
  login_required: boolean;
  login_url?: string;
  captcha_detect?: string;
  login_detect?: string;
  auth_complete_detect?: AuthCompleteDetect;
}

export interface AuthCompleteDetect {
  method: string;
  value: string;
}

export interface ExtractionRuleSet {
  browse_url?: string;
  detail_url?: string;
  browse?: ExtractionGroup;
  detail?: ExtractionGroup;
  search?: ExtractionGroup;
  chapters?: ExtractionGroup;
  content?: ExtractionGroup;
}

export interface ExtractionGroup {
  list_selector?: string;
  fields: Record<string, ExtractionRule>;
}

export interface ExtractionRule {
  selector: string;
  attr?: string;
  filter?: string;
  default?: string;
}

export interface SearchConfig {
  url_template: string;
  method?: string;
  body?: string;
  charset?: string;
  headers?: Record<string, string>;
}

export interface PaginationConfig {
  next_selector?: string;
  page_param?: string;
  max_pages?: number;
}

export interface ScriptConfig {
  file?: string;
  inline?: string;
  spider_ext?: string;
  spider_class?: string;
}

export interface RuleSummary {
  id: string;
  name: string;
  base_url: string;
  content_type: string;
  origin_format?: string;
  enabled: boolean;
  group?: string;
  has_search: boolean;
  health_status: string;
  health_checked_at?: string;
}

export interface DuplicateGroup {
  impl_hash: string;
  rules: RuleSummary[];
}

export interface SkippedDedupRule {
  name: string;
  existing_name: string;
}
