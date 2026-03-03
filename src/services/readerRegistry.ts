import type { Component } from 'vue';
import type { ContentType } from '@/types/content';

export interface ReaderConfig {
  supportsProgress: boolean;
  supportsOffline: boolean;
  fullscreen: boolean;
}

export interface ReaderEntry {
  card: Component;
  reader: Component;
  detailSection: Component;
  config: ReaderConfig;
}

const registry = new Map<ContentType, ReaderEntry>();

export function registerReader(type: ContentType, entry: ReaderEntry): void {
  registry.set(type, entry);
}

export function getReaderEntry(type: ContentType): ReaderEntry | undefined {
  return registry.get(type);
}

export function getRegisteredTypes(): ContentType[] {
  return [...registry.keys()];
}

export function hasReader(type: ContentType): boolean {
  return registry.has(type);
}
