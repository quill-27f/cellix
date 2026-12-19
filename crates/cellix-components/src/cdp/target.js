// Called only in the isolated world created for the approved top document.
// Inspect and position a target here. Only CDP may generate input.
function (expected, action) {
    const fail = error => ({error});
    if (location.href !== expected) return fail("The page changed. Request permission again.");
    let el;
    const rect = element => {
        const r = element.getBoundingClientRect();
        return [r.left, r.top, r.right, r.bottom];
    };
    if (action.ref) {
        el = this;
    } else if (action.selector) {
        if (/[\[\]:]/.test(action.selector.replace(/:nth-of-type\(\d+\)/g,"")))
            return fail("Use a selector from tree without attribute or state tests");
        try {
            const matches = document.querySelectorAll(action.selector);
            if (matches.length !== 1) return fail("Choose exactly one matching element from tree");
            el = matches[0];
        } catch { return fail("Choose a reference from tree"); }
    } else if (action.at) {
        el = document.elementFromPoint(...action.at);
    } else {
        el = document.activeElement;
    }
    if (!el || el.ownerDocument !== document || !el.isConnected || !(el instanceof Element))
        return fail("This target is no longer available");
    if (el.closest("iframe,frame,object,embed,[inert],[hidden],:disabled,[aria-disabled=true]") ||
        el.matches("input[type=password],input[type=file],input[type=hidden]") ||
        el.closest("form")?.querySelector("input[type=password]"))
        return fail("Leave private or unavailable controls to the person");
    const privateField = /(pass(word|code|key|wd)?|secret|credit.card|card.number|security.code|cvv|otp|one.time|cc-|current-password|new-password|api.key|user.?name|sign.?in|log.?in)/i;
    if (privateField.test([el.getAttribute("autocomplete"),el.id,el.getAttribute("name"),
        el.getAttribute("aria-label"),el.getAttribute("placeholder")].join(" ")))
        return fail("Credentials and account controls belong to the person");
    if (action.edit && (!el.matches("input,textarea") && !el.isContentEditable || el.readOnly ||
        (el.matches("input") && !/^(text|search|email|number|url|tel|date|time)$/.test(el.type))))
        return fail("Choose an editable field");
    if (action.press) {
        const link = el.closest("a[href]");
        if (link) {
            const url = new URL(link.href,location.href);
            if (url.origin !== location.origin || url.username || url.password)
                return fail("Open the destination separately to request site permission");
            if (/logout|signout|log-out|sign-out|password/i.test(url.pathname))
                return fail("Leave account controls to the person");
        }
        const control=el.closest('a,button,input,[role=button],[role=link]');
        if (control && /sign.?out|log.?out|sign.?in|log.?in|password|passkey|checkout/i.test(
            [control.innerText, control.getAttribute("aria-label"),control.getAttribute("title")].join(" ")))
            return fail("Leave account controls to the person");
    }
    if (action.measure) {
        const [l,t,r,b] = rect(el);
        return {box:[l+scrollX,t+scrollY,r+scrollX,b+scrollY]};
    }
    if (action.selector || action.ref) {
        el.scrollIntoView({block:"nearest",inline:"nearest",behavior:"instant"});
        const [l,t,r,b] = rect(el);
        const x = Math.floor((Math.max(l,0)+Math.min(r,innerWidth))/2);
        const y = Math.floor((Math.max(t,0)+Math.min(b,innerHeight))/2);
        if (!el.contains(document.elementFromPoint(x,y))) return fail("This element is hidden or covered");
        return {x,y};
    }
    return {box:rect(el)};
}
