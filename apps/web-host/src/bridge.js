(() => {
  const isLocalOrigin =
    location.origin === "https://quotamochi.local" ||
    location.origin === "quotamochi://local" ||
    (location.protocol === "quotamochi:" && location.host === "local");
  if (window !== window.top || !isLocalOrigin) return;

  const TEXT_INPUT_TYPES = new Set([
    "",
    "text",
    "search",
    "url",
    "tel",
    "email",
    "password",
    "number",
  ]);
  function isEditableTarget(target) {
    const el = target && target.nodeType === 1 ? target : target && target.parentElement;
    if (!el || typeof el.closest !== "function") return false;
    const editable = el.closest("input, textarea, [contenteditable]");
    if (!editable) return false;
    if (editable.tagName === "TEXTAREA") return !editable.disabled;
    if (editable.tagName === "INPUT") {
      const type = String(editable.getAttribute("type") || "text").toLowerCase();
      return TEXT_INPUT_TYPES.has(type) && !editable.disabled;
    }
    return !!editable.isContentEditable;
  }
  function hasActiveSelection() {
    try {
      const selection = window.getSelection ? window.getSelection() : null;
      return !!(
        selection &&
        !selection.isCollapsed &&
        String(selection.toString()).trim().length > 0
      );
    } catch (_) {
      return false;
    }
  }
  // Suppress raw browser context menu (Back/Reload/Save as/Print/More tools)
  // while letting custom app context menus run first and preserving OS Cut/Copy/Paste
  // inside editable inputs and active text selections.
  window.addEventListener("contextmenu", (event) => {
    if (event.defaultPrevented) return;
    if (isEditableTarget(event.target) || hasActiveSelection()) return;
    event.preventDefault();
  });

  const startup = Object.freeze(window.__quotaMochiStartup);
  delete window.__quotaMochiStartup;
  const pending = new Map();
  let nextId = 0;
  Object.defineProperty(window, "QuotaMochiHost", {
    value: Object.freeze({
      startup,
      request(action) {
        return new Promise((resolve, reject) => {
          const id = ++nextId;
          const timer = setTimeout(() => {
            pending.delete(id);
            reject(new Error("QuotaMochi host did not acknowledge this request"));
          }, action.type === "browseAccount" || action.type === "themeFile" ? 600000 : 10000);
          pending.set(id, { resolve, reject, timer });
          try {
            window.ipc.postMessage(JSON.stringify({ apiVersion: startup.apiVersion, id, action }));
          } catch (error) {
            clearTimeout(timer);
            pending.delete(id);
            reject(error);
          }
        });
      },
      receive(id, result) {
        const request = pending.get(id);
        if (!request) return;
        pending.delete(id);
        clearTimeout(request.timer);
        if (Object.hasOwn(result, "Ok")) request.resolve(result.Ok);
        else request.reject(new Error(result.Err));
      },
      navigate(page) {
        window.dispatchEvent(new CustomEvent("quotamochi:navigate", { detail: page }));
      }
    })
  });
})();
