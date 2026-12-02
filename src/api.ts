import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export const inTauri = "__TAURI_INTERNALS__" in window;

/** Dev-only hook (src/dev.ts): answers a command instead of the backend when it returns a promise. */
type Intercept = (cmd: string, args?: Record<string, unknown>) => Promise<unknown> | undefined;
let intercept: Intercept | null = null;

export function setIntercept(fn: Intercept) {
  intercept = fn;
}

export function call<T = void>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const mocked = intercept?.(cmd, args);
  if (mocked) return mocked as Promise<T>;
  return invoke<T>(cmd, args);
}

export function on<T>(event: string, cb: (payload: T) => void) {
  if (inTauri) listen<T>(event, (e) => cb(e.payload));
}
