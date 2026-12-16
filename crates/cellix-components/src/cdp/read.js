// Called as a function in the main document. The application supplies a
// typed operation and the precise URL it approved. Never return HTML,
// form values, storage or frame contents.
(action, expected) => {
    const fail = error => ({error});
    if (location.href !== expected) return fail("The page changed. Ask again on the current page.");
    const hidden = '[hidden],[inert],[aria-hidden="true"],script,style,noscript,template';
    const field = 'input,textarea,select,[contenteditable], [role="textbox"]';
    const visible = el => !el.closest(hidden) && el.getClientRects().length &&
        getComputedStyle(el).visibility === "visible";
    const text = el => {
        if (!el || el.closest(field)) return "";
        const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        let chunks = [], length = 0;
        for (let node; (node = walker.nextNode()) && length < 65536;) {
            const parent = node.parentElement;
            if (!node.data.trim() || !parent || parent.closest(field) || !visible(parent)) continue;
            const part = node.data.trim().replace(/\s+/g," ").slice(0,65536-length);
            chunks.push(part);
            length += part.length + 1;
        }
        return chunks.join("\n");
    };
    const credentials = /(pass(word|code|key|wd)?|secret|credit.card|card.number|security.code|cvv|otp|one.time|cc-|current-password|new-password|api.key|user.?name|sign.?in|log.?in)/i;
    const restricted = el => el.matches('input[type="password"],input[type="file"],input[type="hidden"]') ||
        credentials.test([el.getAttribute("autocomplete"),el.id,el.getAttribute("name"),
            el.getAttribute("aria-label"),el.getAttribute("placeholder")].join(" ")) ||
        el.closest('form')?.querySelector('input[type="password"]');
    if (action.op === "read") return {output:text(document.body)};
    if (action.op === "screenshot") {
        if ([...document.querySelectorAll(field)].some(el => visible(el) && restricted(el)))
            return fail("A private field is visible. Leave this page to the person.");
        return {output:"ready"};
    }
    return fail("Unknown page operation");
}
