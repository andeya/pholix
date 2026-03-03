import { invoke } from '@tauri-apps/api/core';

export interface AppErrorPayload {
  kind: string;
  message: string;
}

export class AppError extends Error {
  kind: string;

  constructor(payload: AppErrorPayload) {
    super(payload.message);
    this.name = 'AppError';
    this.kind = payload.kind;
  }

  get isAuthCancelled(): boolean {
    return this.kind === 'auth_cancelled';
  }

  get isNetwork(): boolean {
    return this.kind === 'network';
  }

  get isTimeout(): boolean {
    return this.kind === 'timeout';
  }
}

export async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (error: unknown) {
    if (error && typeof error === 'object' && 'kind' in error && 'message' in error) {
      throw new AppError(error as AppErrorPayload);
    }
    throw new Error(typeof error === 'string' ? error : 'Unknown IPC error');
  }
}
