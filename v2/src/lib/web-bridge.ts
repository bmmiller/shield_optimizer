// Web bridge. With VITE_WEB=1 the app runs in an ordinary browser, served by
// `crates/web-server` (the Docker web app), and every `invoke()` goes to that
// server, which runs the desktop app's real command layer. Unlike demo mode
// nothing here answers an app command itself: they are forwarded verbatim.
//
// Desktop-only plugin calls get browser equivalents: file pickers upload the
// chosen file to the server and hand the app its server path, folder pickers
// hand it a fresh server folder whose contents the browser then downloads,
// links open in a new tab, and the self-updater is off (the image is updated
// by pulling a new one). `Channel` progress messages arrive as server-sent
// events from /api/channel.
//
// Wired in `+layout.ts` behind the flag; never part of a desktop build.

import { installWebConfirm } from "./web-confirm";

type Callback = (payload: unknown) => void;

interface ServerInfo {
  version: string;
  apk_dir: string;
}

type DialogFilter = { name?: string; extensions?: string[] };
interface OpenOptions {
  directory?: boolean;
  multiple?: boolean;
  filters?: DialogFilter[];
  title?: string;
}

async function post<T>(
  url: string,
  body?: BodyInit,
  headers?: HeadersInit,
): Promise<T> {
  const response = await fetch(url, { method: "POST", body, headers });
  if (!response.ok)
    throw new Error(
      (await response.text()) || `${url}: HTTP ${response.status}`,
    );
  return (await response.json()) as T;
}

function download(path: string): void {
  const a = document.createElement("a");
  a.href = `/api/download?path=${encodeURIComponent(path)}`;
  a.download = "";
  a.rel = "noopener";
  document.body.appendChild(a);
  a.click();
  a.remove();
}

/// Lets the person pick a file in the browser and uploads it. Resolves the
/// server path, or null when they cancel.
function pickAndUpload(options: OpenOptions): Promise<string | null> {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    const extensions = (options.filters ?? []).flatMap(
      (f) => f.extensions ?? [],
    );
    if (extensions.length && !extensions.includes("*")) {
      input.accept = extensions.map((e) => `.${e}`).join(",");
    }
    input.style.display = "none";
    document.body.appendChild(input);
    let settled = false;
    const finish = (value: string | null, error?: unknown) => {
      if (settled) return;
      settled = true;
      input.remove();
      if (error) reject(error);
      else resolve(value);
    };
    input.addEventListener("cancel", () => finish(null));
    input.addEventListener("change", async () => {
      const file = input.files?.[0];
      if (!file) return finish(null);
      try {
        const { path } = await post<{ path: string }>(
          `/api/upload?name=${encodeURIComponent(file.name)}`,
          file,
          { "content-type": "application/octet-stream" },
        );
        finish(path);
      } catch (e) {
        finish(null, e);
      }
    });
    input.click();
  });
}

export function installWebBridge(): void {
  installWebConfirm();
  const callbacks = new Map<number, Callback>();
  // Callback ids are per browser tab but channel messages are broadcast to
  // every tab, so each tab numbers from its own random base.
  let nextId = 1 + Math.floor(Math.random() * 2 ** 30);
  /// Server folders handed out by folder pickers, downloaded once a command
  /// that was given one finishes.
  const pendingDownloads = new Set<string>();
  let info: Promise<ServerInfo> | null = null;
  const serverInfo = () =>
    (info ??= fetch("/api/info").then((r) => r.json() as Promise<ServerInfo>));

  const events = new EventSource("/api/channel");
  events.onmessage = (event) => {
    try {
      const { id, index, message } = JSON.parse(event.data) as {
        id: number;
        index: number;
        message: unknown;
      };
      callbacks.get(id)?.({ message, index });
    } catch {
      // A malformed message is dropped; the command's own result still arrives.
    }
  };

  async function plugin(
    cmd: string,
    args: Record<string, unknown>,
  ): Promise<unknown> {
    switch (cmd) {
      case "plugin:dialog|open": {
        const options = (args.options ?? {}) as OpenOptions;
        if (!options.directory) return pickAndUpload(options);
        // The sideload tab's "choose a folder" scans for APKs: that is the
        // server's APK folder. Other folder pickers choose where a command
        // writes files, which then download to the browser.
        const title = (options.title ?? "").toLowerCase();
        const kind =
          title.includes("download") || title.includes("backup")
            ? "downloads"
            : "apks";
        const { path } = await post<{ path: string }>(
          `/api/folder?kind=${kind}`,
        );
        if (kind === "downloads") pendingDownloads.add(path);
        return path;
      }
      case "plugin:dialog|save":
        return null;
      case "plugin:dialog|message":
      case "plugin:dialog|ask":
      case "plugin:dialog|confirm":
        // Unused here: outside Tauri, $lib/confirm asks with the browser's own
        // dialog. Should anything ask through the plugin, the safe answer is no.
        return "Cancel";
      case "plugin:opener|open_url": {
        const url = String(args.url ?? "");
        if (/^https?:\/\//i.test(url) || url.startsWith("mailto:"))
          window.open(url, "_blank", "noopener");
        return null;
      }
      case "plugin:opener|reveal_item_in_dir":
      case "plugin:opener|open_path": {
        const paths =
          (args.paths as string[] | undefined) ??
          (args.path ? [String(args.path)] : []);
        for (const p of paths) download(p);
        return null;
      }
      case "plugin:app|version":
        return (await serverInfo()).version;
      case "plugin:app|name":
        return "ATV Optimizer";
      case "plugin:app|tauri_version":
        return "2";
      case "plugin:app|identifier":
        return "com.atvoptimizer.app";
      case "plugin:updater|check":
        return null;
      case "plugin:process|restart":
        window.location.reload();
        return null;
      case "plugin:event|listen":
        // The only backend event is a support-tier refresh notice; the next
        // page load picks the new tiers up instead.
        return 0;
      default:
        // Window, webview and window-state calls have no browser meaning.
        return null;
    }
  }

  const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
  async function invoke(
    cmd: string,
    args: Record<string, unknown> = {},
  ): Promise<unknown> {
    if (cmd.startsWith("plugin:")) return plugin(cmd, args);
    if (cmd === "open_log_dir") {
      // No folder to open in a browser: download the logs instead.
      download(String(await invoke("log_dir_path")));
      return null;
    }
    const response = await fetch("/api/invoke", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ cmd, args }),
    });
    if (response.status === 401) {
      // Signed out, or the password changed: back to the sign-in page.
      window.location.href = "/login";
      throw "Sign in again.";
    }
    if (!response.ok) throw `The server answered HTTP ${response.status}.`;
    const result = (await response.json()) as {
      ok: boolean;
      value?: unknown;
      error?: unknown;
    };
    if (!result.ok) throw result.error;
    if (pendingDownloads.size) {
      for (const value of Object.values(args)) {
        if (typeof value === "string" && pendingDownloads.has(value)) {
          pendingDownloads.delete(value);
          download(value);
        }
      }
    }
    return result.value;
  }

  w.__TAURI_INTERNALS__ = {
    invoke,
    transformCallback: (cb: Callback, once = false) => {
      const id = nextId++;
      callbacks.set(id, (payload) => {
        if (once) callbacks.delete(id);
        cb(payload);
      });
      return id;
    },
    unregisterCallback: (id: number) => callbacks.delete(id),
    convertFileSrc: (path: string) =>
      `/api/download?path=${encodeURIComponent(path)}`,
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { label: "main", windowLabel: "main" },
    },
  };
}
