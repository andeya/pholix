export interface Subscription {
  id: string;
  url: string;
  name?: string;
  format?: string;
  last_updated?: string;
  update_status: string;
  rule_count: number;
  created_at: string;
}
