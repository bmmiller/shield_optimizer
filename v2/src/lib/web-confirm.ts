// Web app only (VITE_WEB=1): confirmations as a dialog in the page instead of
// the browser's own box.
//
// Outside the desktop app, $lib/confirm asks through the browser's built-in
// confirmation and awaits the answer, so a replacement that returns a Promise
// works unchanged there: this one shows the app's own dialog and settles with
// true (OK) or false (Cancel, Escape or a click outside it).

import "./web-confirm.css";

let open: Promise<boolean> | null = null;

function ask(message: string): Promise<boolean> {
  // $lib/confirm already refuses a second question while one is open; this
  // keeps any other caller from stacking dialogs.
  if (open) return Promise.resolve(false);

  open = new Promise<boolean>((resolve) => {
    const previousFocus = document.activeElement as HTMLElement | null;

    const backdrop = document.createElement("div");
    backdrop.className = "web-confirm-backdrop";

    const dialog = document.createElement("div");
    dialog.className = "web-confirm";
    dialog.setAttribute("role", "alertdialog");
    dialog.setAttribute("aria-modal", "true");
    dialog.setAttribute("aria-labelledby", "web-confirm-title");
    dialog.setAttribute("aria-describedby", "web-confirm-message");

    const title = document.createElement("h2");
    title.id = "web-confirm-title";
    title.textContent = "ATV Optimizer";

    const text = document.createElement("p");
    text.id = "web-confirm-message";
    text.textContent = message;

    const actions = document.createElement("div");
    actions.className = "web-confirm-actions";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = "Cancel";
    const ok = document.createElement("button");
    ok.type = "button";
    ok.className = "primary";
    ok.textContent = "OK";
    actions.append(cancel, ok);

    dialog.append(title, text, actions);
    document.body.append(backdrop, dialog);

    const finish = (answer: boolean) => {
      document.removeEventListener("keydown", onKey, true);
      backdrop.remove();
      dialog.remove();
      open = null;
      previousFocus?.focus?.();
      resolve(answer);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        finish(false);
      } else if (e.key === "Tab") {
        // Keep focus on the two buttons while the dialog is open.
        e.preventDefault();
        (document.activeElement === ok ? cancel : ok).focus();
      }
    };
    document.addEventListener("keydown", onKey, true);
    backdrop.addEventListener("click", () => finish(false));
    cancel.addEventListener("click", () => finish(false));
    ok.addEventListener("click", () => finish(true));
    // These questions guard consequential actions: Enter alone shouldn't
    // agree to one, so Cancel starts with the focus.
    cancel.focus();
  });
  return open;
}

export function installWebConfirm(): void {
  (window as unknown as { confirm: (message?: string) => unknown }).confirm = (
    message?: string,
  ) => ask(String(message ?? ""));
}
