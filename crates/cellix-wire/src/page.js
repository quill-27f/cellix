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
    const name = el => {
        const labelled = (el.getAttribute("aria-labelledby") || "").split(/\s+/)
            .map(id => text(document.getElementById(id))).join(" ").trim();
        const label = labelled || el.getAttribute("aria-label") || el.getAttribute("alt") ||
            (el.labels && Array.from(el.labels,text).join(" ")) || el.getAttribute("placeholder") ||
            el.getAttribute("title") || text(el);
        return label.slice(0,180).replace(/\s+/g," ").trim();
    };
    const selector = el => {
        const path = [];
        for (let n=el; n; n=n.parentElement) {
            if (n.id) {path.unshift("#"+CSS.escape(n.id));break;}
            let i=1;
            for (let p=n.previousElementSibling;p;p=p.previousElementSibling) if (p.localName===n.localName) ++i;
            path.unshift(CSS.escape(n.localName)+":nth-of-type("+i+")");
        }
        return path.join(" > ");
    };
    const implicit = {button:"button",select:"combobox",textarea:"textbox",img:"img",nav:"navigation",
        main:"main",article:"article",aside:"complementary",header:"banner",footer:"contentinfo",
        ul:"list",ol:"list",li:"listitem",table:"table",tr:"row",td:"cell",th:"columnheader",
        form:"form",dialog:"dialog",p:"paragraph",summary:"button",details:"group",progress:"progressbar"};
    const role = el => {
        if(el.hasAttribute("role")) return el.getAttribute("role");
        if(el.matches("h1,h2,h3,h4,h5,h6")) return "heading";
        if(el.matches("a[href]")) return "link";
        if(el.matches("input")) return ({checkbox:"checkbox",radio:"radio",range:"slider",number:"spinbutton",
            submit:"button",reset:"button",button:"button",search:"searchbox"})[el.type] || "textbox";
        if(el.isContentEditable && !el.parentElement?.isContentEditable) return "textbox";
        return implicit[el.localName] || "";
    };
    if (action.op === "read") return {output:text(document.body)};
    if (action.op === "tree" || action.op === "find") {
        const terms = action.text?.toLowerCase();
        const lines = [], depths = new WeakMap();
        for (const el of document.querySelectorAll("body *")) {
            if (lines.length >= 400) break;
            const depth = depths.get(el.parentElement) || 0;
            const kind = role(el);
            depths.set(el,depth + (kind ? 1 : 0));
            if ((!kind && (!terms || el.childElementCount)) || !visible(el)) continue;
            const container = /^(navigation|main|article|group|banner|contentinfo|table|row|form|list|complementary)$/.test(kind);
            const label = container ? el.getAttribute("aria-label") || "" : name(el);
            if (terms && ![kind,label,el.id].join(" ").toLowerCase().includes(terms)) continue;
            const states = [];
            if (el.matches(":disabled,[aria-disabled=true]")) states.push("disabled");
            if (el.matches(":checked,[aria-checked=true]")) states.push("checked");
            if (el.matches("[aria-expanded=true]")) states.push("expanded");
            if (el.matches("[aria-selected=true]")) states.push("selected");
            if (el.matches("input,textarea") && restricted(el)) states.push("private");
            lines.push("  ".repeat(terms ? 0 : Math.min(depth,12))+
                [kind || "text",JSON.stringify(label.slice(0,180)),...states,selector(el)].join(" "));
        }
        return {output:lines.join("\n").slice(0,65536)};
    }
    if (action.op === "scroll") {
        window.scrollBy({top:action.pixels,behavior:"instant"});
        return {output:"Scrolled to "+Math.round(window.scrollY)};
    }
    if (action.op === "screenshot") {
        if ([...document.querySelectorAll(field)].some(el => visible(el) && restricted(el)))
            return fail("A private field is visible. Leave this page to the person.");
        return {output:"ready"};
    }
    if (!["type","fill","click"].includes(action.op)) return fail("Unknown page operation");
    let matches;
    try {
        if (/[\[\]:]/.test(action.selector.replace(/:nth-of-type\(\d+\)/g,"")))
            return fail("Use a selector from tree without attribute or state tests");
        matches = document.querySelectorAll(action.selector);
    } catch {return fail("Invalid selector. Choose an element from tree.");}
    if (matches.length !== 1) return fail("Choose exactly one matching element from tree");
    const el = matches[0];
    if (!visible(el) || el.matches(":disabled,[aria-disabled=true]")) return fail("This element is hidden or disabled");
    if (restricted(el) || (action.op==="click" && /sign.?out|log.?out|sign.?in|log.?in|password|passkey|checkout/i.test(name(el))))
        return fail("Credentials and account controls belong to the person");
    el.scrollIntoView({block:"nearest",inline:"nearest"});
    if (action.op === "click") {
        if (typeof el.click !== "function") return fail("This element cannot be clicked");
        const link = el.closest("a[href]");
        if (link) {
            const url = new URL(link.href,location.href);
            if (url.origin !== location.origin || url.username || url.password)
                return fail("Open the destination separately to request site permission");
            if (/logout|signout|log-out|sign-out|password/i.test(url.pathname))
                return fail("Leave account controls to the person");
        }
        el.click();
        return {output:"Clicked"};
    }
    if (!el.matches("input,textarea,select") || el.readOnly ||
        (el.matches("input") && !/^(text|search|email|number|url|tel|date|time)$/.test(el.type)))
        return fail("Choose an editable field");
    el.focus();
    if (!el.dispatchEvent(new InputEvent("beforeinput",{bubbles:true,cancelable:true,inputType:"insertText",data:action.text})))
        return fail("The page refused this edit");
    const next = action.op==="type" ? el.value+action.text : action.text;
    if (el.matches("select") && ![...el.options].some(o=>o.value===next)) return fail("Unknown option");
    const proto = el.matches("input") ? HTMLInputElement.prototype :
        el.matches("textarea") ? HTMLTextAreaElement.prototype : HTMLSelectElement.prototype;
    Object.getOwnPropertyDescriptor(proto,"value").set.call(el,next);
    el.dispatchEvent(new InputEvent("input",{bubbles:true,inputType:"insertText",data:action.text}));
    el.dispatchEvent(new Event("change",{bubbles:true}));
    return {output:action.op==="type" ? "Typed" : "Filled"};
}
