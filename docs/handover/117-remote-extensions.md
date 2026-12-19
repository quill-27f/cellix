# #117 · Extensions in remote workspaces: unsupported in 0.39.0 (claude-browser, 17 December)

Result for the gaps file's "Results" (the original is in codex-server's `.handover/BROWSER-039-gaps.md`, read only for this branch).

CEF 158's SDK has no extension API: no `cef_extension.h`, no `CefRequestContext::LoadExtension`. Extensions exist only in the Chrome-style default profile, which is how local ones run. A remote workspace's profile is an off-the-record Alloy context (`cellix_page_profile`) that cannot host them. The one route, a Chrome-style incognito profile per machine, needs a spike on a cold Desktop build, and the lead chose (b): unsupported in 0.39.0.

Where the person sees it: the Extensions button in the toolbar and in Browser options of a remote workspace opens this note. "Extensions run in this Mac's own workspaces. For <machine>, browsing data stays on that machine, and Chromium can't run extensions there without keeping their data on this Mac." Local workspaces are unchanged. Unsupported kinds in remote workspaces: every kind (unpacked, Web Store, popups, action badges).
