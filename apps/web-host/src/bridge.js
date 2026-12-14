(() => {
  if (window !== window.top || location.origin !== "https://quotamochi.local") return;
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
