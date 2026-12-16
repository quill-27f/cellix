// An SSH preview can have separate application, API and live-reload
// ports. Resolve only the origin. Chromium sends the original request,
// including its body, credentials mode, CSP and CORS checks.
(() => {
    const local = /^(?:localhost\.*|127\.\d+\.\d+\.\d+|\[::1\]|\[::ffff:7f[0-9a-f]{2}:[0-9a-f]+\])$/;
    if (!local.test(location.hostname)) return;
    const ask = window.prompt.bind(window);
    const routes = new Map();
    function route(input) {
        const url = new URL(input, document.baseURI);
        if (!/^(https?|wss?):$/.test(url.protocol) ||
            !local.test(url.hostname) ||
            url.host === location.host) return input;
        if (url.username || url.password) throw new TypeError("Invalid preview address");
        const origin = url.origin.replace(/^ws/, "http");
        if (!routes.has(origin)) {
            // Constructors such as WebSocket and XHR.open need the URL
            // synchronously. The UI delegate replies after the SSH worker
            // confirms a listener. No UI thread waits on the SSH process.
            const reply = ask("Cellix SSH port", origin);
            if (!reply) throw new TypeError("Could not forward the SSH preview port");
            routes.set(origin, new URL(reply).host);
        }
        url.host = routes.get(origin);
        return url.href;
    }

    const fetch = window.fetch;
    window.fetch = async function(input, init) {
        if (input instanceof Request) {
            const url = route(input.url);
            if (url !== input.url) input = new Request(url, input);
        } else input = route(input);
        return fetch.call(this, input, init);
    };
    const open = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function(method, url, ...args) {
        return open.call(this, method, route(url), ...args);
    };
    for (const name of ["WebSocket", "EventSource"]) {
        const ctor = window[name];
        if (ctor) window[name] = new Proxy(ctor, {
            construct(target, [url, ...args], type) {
                return Reflect.construct(target, [route(url), ...args], type);
            }
        });
    }
})();
