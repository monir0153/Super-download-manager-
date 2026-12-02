import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
export const inTauri = "__TAURI_INTERNALS__" in window;
let intercept = null;
export function setIntercept(fn) {
    intercept = fn;
}
export function call(cmd, args) {
    const mocked = intercept?.(cmd, args);
    if (mocked)
        return mocked;
    return invoke(cmd, args);
}
export function on(event, cb) {
    if (inTauri)
        listen(event, (e) => cb(e.payload));
}
