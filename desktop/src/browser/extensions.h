// The embedded Alloy view rejects chrome://extensions. Use a separate
// Chrome-style window owned by the person. It has no Cellix tab, agent commands
// or access to SSH request contexts.
#pragma once
#include "include/cef_client.h"
#include "include/cef_command_ids.h"

namespace {
class Extensions final : public CefClient,
                         public CefCommandHandler,
                         public CefLifeSpanHandler,
                         public CefRequestHandler,
                         public CefDialogHandler,
                         public CefDisplayHandler {
 public:
  static void Open() {
    if (browser_) {
      NSView *view = (__bridge NSView *)browser_->GetHost()->GetWindowHandle();
      [view.window makeKeyAndOrderFront:nil];
      return;
    }
    if (pending_) return;
    closing_ = false;
    CefWindowInfo info;
    info.runtime_style = CEF_RUNTIME_STYLE_CHROME;
    pending_ =
        CefBrowserHost::CreateBrowser(info, new Extensions, "chrome://extensions/", CefBrowserSettings(),
                                      nullptr, CefRequestContext::GetGlobalContext());
  }
  static void Close() {
    closing_ = true;
    if (browser_) browser_->GetHost()->CloseBrowser(true);
  }
  static bool Active() { return pending_ || browser_; }

  CefRefPtr<CefCommandHandler> GetCommandHandler() override { return this; }
  bool OnChromeCommand(CefRefPtr<CefBrowser>, int command, cef_window_open_disposition_t) override {
    // The manager isn't another browsing window. Avoid new profiles,
    // tabs and windows that Cellix couldn't account for on shutdown.
    return command != IDC_CLOSE_WINDOW && command != IDC_CLOSE_TAB && command != IDC_FIND &&
           command != IDC_RELOAD && command != IDC_ZOOM_PLUS && command != IDC_ZOOM_MINUS &&
           command != IDC_ZOOM_NORMAL;
  }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefDialogHandler> GetDialogHandler() override { return this; }
  void OnAfterCreated(CefRefPtr<CefBrowser> b) override {
    pending_ = false;
    browser_ = b;
    if (closing_) Close();
  }
  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    browser_ = nullptr;
    closing_ = false;
  }
  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request, bool,
                      bool) override {
    return frame->IsMain() && !request->GetURL().ToString().starts_with("chrome://extensions/");
  }
  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString &, const CefString &,
                     WindowOpenDisposition, bool, const CefPopupFeatures &, CefWindowInfo &,
                     CefRefPtr<CefClient> &, CefBrowserSettings &, CefRefPtr<CefDictionaryValue> &,
                     bool *) override {
    return true;
  }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString &, WindowOpenDisposition,
                        bool) override {
    return true;
  }

  bool OnFileDialog(CefRefPtr<CefBrowser> b, FileDialogMode mode, const CefString &, const CefString &,
                    const std::vector<CefString> &filters, const std::vector<CefString> &,
                    const std::vector<CefString> &, CefRefPtr<CefFileDialogCallback> done) override {
    // CEF 158 reports the unpacked folder request as FILE_DIALOG_OPEN.
    if (mode != FILE_DIALOG_OPEN || !filters.empty()) return false;
    NSView *view = (__bridge NSView *)b->GetHost()->GetWindowHandle();
    if (!view.window) {
      done->Cancel();
      return true;
    }
#ifdef CELLIX_VISUAL
    if (!fixture_.empty()) {
      done->Continue({CefString(fixture_)});
      return true;
    }
#endif
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    panel.canChooseDirectories = YES;
    panel.canChooseFiles = NO;
    panel.message =
        @"Only choose an extension you trust. It may read or change pages in all local workspaces.";
    [panel beginSheetModalForWindow:view.window
                  completionHandler:^(NSModalResponse result) {
                    if (result == NSModalResponseOK && panel.URL.fileSystemRepresentation)
                      done->Continue({CefString(panel.URL.fileSystemRepresentation)});
                    else
                      done->Cancel();
                  }];
    return true;
  }

#ifdef CELLIX_VISUAL
  // Drive Chromium's own controls. Only the folder picker gets a test path.
  static bool Exercise(const char *folder) {
    if (!browser_ || browser_->IsLoading()) return false;
    auto frame = browser_->GetMainFrame();
    if (!frame || frame->GetURL() != "chrome://extensions/") return false;
    if (!folder) {
      frame->ExecuteJavaScript(R"JS(
        const list = setInterval(() => {
          const toggle = document.querySelector("extensions-manager")?.shadowRoot
            ?.querySelector("extensions-item-list")?.shadowRoot
            ?.querySelector("extensions-item")?.shadowRoot?.querySelector("#enableToggle");
          if (!toggle?.checked) return;
          clearInterval(list);
          toggle.click();
          const disabled = setInterval(async () => {
            const all = await chrome.developerPrivate.getExtensionsInfo();
            if (!all.some(x => x.name === "Cellix fixture" && x.state === "DISABLED")) return;
            clearInterval(disabled);
            document.title = "Fixture disabled";
          }, 50);
        }, 50);
      )JS",
                               frame->GetURL(), 0);
      return true;
    }
    fixture_ = folder;
    frame->ExecuteJavaScript(R"JS(
      const manager = () => document.querySelector("extensions-manager")?.shadowRoot;
      const setup = setInterval(() => {
        const toolbar = manager()?.querySelector("extensions-toolbar")?.shadowRoot;
        if (!toolbar?.querySelector("#devMode")) return;
        clearInterval(setup);
        toolbar.querySelector("#devMode").click();
        const open = setInterval(() => {
          const button = toolbar.querySelector("#loadUnpacked");
          if (!button?.clientHeight || button.disabled) return;
          clearInterval(open);
          button.click();
        }, 50);
        const installed = setInterval(async () => {
          const all = await chrome.developerPrivate.getExtensionsInfo();
          if (!all.some(x => x.name === "Cellix fixture" && x.state === "ENABLED")) return;
          clearInterval(installed);
          document.title = "Fixture installed";
        }, 50);
      }, 50);
    )JS",
                             frame->GetURL(), 0);
    return true;
  }
  static bool Done() { return loaded_; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString &s) override {
    if (s == "Fixture installed" || s == "Fixture disabled") loaded_ = true;
  }
  static inline std::string fixture_;
  static inline bool loaded_ = false;
#endif

 private:
  // CEF owns the client. Release the last browser reference in OnBeforeClose.
  static inline bool pending_ = false, closing_ = false;
  static inline CefRefPtr<CefBrowser> browser_;
  IMPLEMENT_REFCOUNTING(Extensions);
};
}  // namespace

extern "C" void cellix_extensions_close() { Extensions::Close(); }
#ifdef CELLIX_VISUAL
extern "C" bool cellix_extensions_test(const char *folder) { return Extensions::Exercise(folder); }
extern "C" bool cellix_extensions_done() { return Extensions::Done(); }
#endif
