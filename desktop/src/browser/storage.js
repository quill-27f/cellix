// Only evaluated by Desktop in a private main-frame world. The server
// supplies JSON data, never script. Do not silently coerce Date, File,
// ArrayBuffer or cyclic structured clones into empty objects.
(async function storage(seed) {
    if (self !== top || !/^https?:$/.test(location.protocol)) return;
    if (seed) {
        if (seed.origin !== location.origin) return;
        const {local, databases} = seed.data;
        if (!localStorage.length) {
            for (const [k, v] of local) localStorage.setItem(k, v);
        }
        // Open before the page's scripts do. A database that already
        // exists in this live context is authoritative.
        for (const {name, version, stores} of databases) {
            const req = indexedDB.open(name, version);
            req.onupgradeneeded = event => {
                if (event.oldVersion !== 0) return req.transaction.abort();
                const db = req.result;
                for (const {name, keyPath, autoIncrement, indexes, rows} of stores) {
                    const store = db.createObjectStore(name, {keyPath, autoIncrement});
                    for (const index of indexes) store.createIndex(index.name, index.keyPath, index);
                    for (const [key, value] of rows) {
                        if (keyPath === null) store.put(value, key);
                        else store.put(value);
                    }
                }
            };
            req.onsuccess = () => req.result.close();
        }
        return;
    }
    const result = {local: Object.entries(localStorage), databases: []};
    const request = req => new Promise((resolve, reject) => {
        req.onerror = () => reject(req.error);
        req.onsuccess = () => resolve(req.result);
    });
    function portable(value, seen = new WeakSet()) {
        if (value === null || typeof value === "boolean" || typeof value === "string") return true;
        if (typeof value === "number") return Number.isFinite(value);
        if (typeof value !== "object" || seen.has(value)) return false;
        if (!Array.isArray(value) && Object.getPrototypeOf(value) !== Object.prototype) return false;
        seen.add(value);
        return Object.values(value).every(item => portable(item, seen));
    }
    let size = JSON.stringify(result).length;
    for (const {name, version} of await indexedDB.databases()) {
        const open = indexedDB.open(name, version);
        open.onupgradeneeded = () => open.transaction.abort();
        const db = await request(open);
        try {
            const stores = [];
            for (const name of db.objectStoreNames) {
                const store = db.transaction(name).objectStore(name);
                const indexes = Array.from(store.indexNames, id => {
                    const {name, keyPath, unique, multiEntry} = store.index(id);
                    return {name, keyPath, unique, multiEntry};
                });
                const rows = [];
                await new Promise((resolve, reject) => {
                    const cursor = store.openCursor();
                    cursor.onerror = () => reject(cursor.error);
                    cursor.onsuccess = () => {
                        const row = cursor.result;
                        if (!row) return resolve();
                        const item = [row.primaryKey, row.value];
                        if (!portable(item)) return reject(new Error("Unsupported structured clone"));
                        size += JSON.stringify(item).length;
                        if (size > 16 * 1024 * 1024) return reject(new Error("Storage too large"));
                        rows.push(item);
                        row.continue();
                    };
                });
                stores.push({name, keyPath: store.keyPath, autoIncrement: store.autoIncrement, indexes, rows});
            }
            result.databases.push({name, version, stores});
        } finally {
            db.close();
        }
    }
    return result;
})
