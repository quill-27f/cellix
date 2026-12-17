// The embedded Alloy view rejects chrome://extensions. Use a separate
// Chrome-style window owned by the person. It has no Cellix tab, agent commands
// or access to SSH request contexts.
#pragma once
#include "include/cef_client.h"
#include "include/cef_command_ids.h"
#include "include/cef_devtools_message_observer.h"

namespace {
class Extensions final : public CefClient,
                         public CefCommandHandler,
                         public CefLoadHandler,
                         public CefDevToolsMessageObserver,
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
    // An extension may try to open a welcome or uninstall page. Never
    // replace the person’s manager or associate a transaction with it.
    if (!pending_ || browser_) {
      b->GetHost()->CloseBrowser(true);
      return;
    }
    pending_ = false;
    browser_ = b;
    observer_ = b->GetHost()->AddDevToolsMessageObserver(this);
    if (closing_) Close();
  }
  void OnBeforeClose(CefRefPtr<CefBrowser> b) override {
    if (!browser_ || !b->IsSame(browser_)) return;
    observer_ = nullptr;
    Complete(false);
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

  // Only the person can start one of these transactions. Bind the picker to
  // a single approved folder and a single chrome://extensions WebContents.
  static bool Apply(const char *id, const char *path, const char *release) {
    if (!release || strlen(release) > 32 || strspn(release, "0123456789.") != strlen(release)) return false;
    bool remove = !*release;
    if (operation_ || closing_ || !id || strlen(id) != 32 ||
        strspn(id, "abcdefghijklmnop") != 32 || (!remove && (!path || !*path))) return false;
    operation_ = true;
    result_ = 0;
    id_ = id;
    release_ = release;
    install_ = remove ? "" : path;
    remove_ = remove;
    started_ = false;
    // The manager might already show an extension's details.
    Open();
    if (browser_ && browser_->GetMainFrame() &&
        browser_->GetMainFrame()->GetURL() != "chrome://extensions/") {
      browser_->GetMainFrame()->LoadURL("chrome://extensions/");
    }
    if (!pending_ && !browser_) {
      Complete(false);
      return false;
    }
    Start();
    return true;
  }
  static int Result() { return result_; }
  static void Complete(bool ok) {
    if (!operation_) return;
    result_ = ok ? 1 : -1;
    operation_ = false;
    install_.clear();
    id_.clear();
  }
  static void Start() {
    if (!browser_ || !operation_ || started_ || browser_->IsLoading()) return;
    auto frame = browser_->GetMainFrame();
    if (!frame || frame->GetURL() != "chrome://extensions/") return;
    started_ = true;
    // The two interpolated values have already been limited to [a-p]
    // and [0-9.]. The file path goes only to the native picker.
    std::string script = "(async()=>{const id='" + id_ + "',version='" + release_ + R"JS(';
      const api = chrome.developerPrivate;
      const delay = () => new Promise(resolve => setTimeout(resolve, 50));
      if (!version) {
        await chrome.management.uninstall(id, {showConfirmDialog:true});
      } else {
        const toolbar = () => document.querySelector("extensions-manager")?.shadowRoot
          ?.querySelector("extensions-toolbar")?.shadowRoot;
        for (let i=0;i<80 && !toolbar()?.querySelector("#devMode");i++) await delay();
        const toggle = toolbar()?.querySelector("#devMode");
        if (!toggle) return false;
        if (!toggle.checked) toggle.click();
        for (let i=0;i<80;i++) {
          const button = toolbar().querySelector("#loadUnpacked");
          if (button?.clientHeight && !button.disabled) {
            button.click();
            break;
          }
          await delay();
        }
      }
      for (let i=0;i<200;i++) {
        await delay();
        const item = (await api.getExtensionsInfo()).find(x => x.id === id);
        if (!version ? !item : item?.state === "ENABLED" && item.version === version) return true;
      }
      return false;
    })())JS";
    auto params = CefDictionaryValue::Create();
    params->SetString("expression", script);
    params->SetBool("awaitPromise", true);
    params->SetBool("returnByValue", true);
    // Forward the person's Remove click. Chromium still presents and owns
    // the final uninstall confirmation.
    params->SetBool("userGesture", remove_);
    request_ = browser_->GetHost()->ExecuteDevToolsMethod(0, "Runtime.evaluate", params);
    if (!request_) Complete(false);
  }
  void OnDevToolsMethodResult(CefRefPtr<CefBrowser> b, int id, bool ok,
                              const void *bytes, size_t size) override {
    if (!operation_ || !browser_ || !b->IsSame(browser_) || id != request_) return;
    NSDictionary *response = ok ? [NSJSONSerialization JSONObjectWithData:
        [NSData dataWithBytes:bytes length:size] options:0 error:nullptr] : nil;
    Complete(install_.empty() && [response[@"result"][@"value"] isEqual:@YES]);
  }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  void OnLoadingStateChange(CefRefPtr<CefBrowser>, bool loading, bool, bool) override {
    if (!loading) Start();
  }
  static inline int request_ = 0;
  static inline CefRefPtr<CefRegistration> observer_;
#ifdef CELLIX_VISUAL
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString &s) override {
    if (s == "Fixture installed" || s == "Fixture disabled") loaded_ = true;
  }
#endif
  static inline std::string install_, id_, release_;
  static inline bool started_ = false, operation_ = false, remove_ = false;
  static inline int result_ = 0;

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
    if (operation_ && started_ && !install_.empty() && browser_ && b->IsSame(browser_) &&
        b->GetMainFrame() && b->GetMainFrame()->GetURL() == "chrome://extensions/") {
      auto approved = std::move(install_);
      install_.clear();
      done->Continue({CefString(approved)});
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
  static void ConfirmRemoval() {
    if (!browser_ || !remove_ || !operation_ || id_!="cbjddaobmdfhbfgdgjocbhklpmclcboe") return;
    NSView *view = (__bridge NSView *)browser_->GetHost()->GetWindowHandle();
    for(NSWindow *w in view.window.childWindows) {
      if(!w.isVisible || ![w.title containsString:@"Word Counter"]) continue;
      NSPoint point=NSMakePoint(w.frame.size.width-55,32);
      for (auto type : {NSEventTypeLeftMouseDown,NSEventTypeLeftMouseUp}) {
        NSEvent *event=[NSEvent mouseEventWithType:type location:point modifierFlags:0
               timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:w.windowNumber
               context:nil eventNumber:0 clickCount:1 pressure:1.0];
        [w sendEvent:event];
      }
    }
  }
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

extern "C" bool cellix_extensions_apply(const char *id, const char *path, const char *release) {
  return Extensions::Apply(id, path, release);
}
extern "C" void cellix_extensions_cancel() { Extensions::Complete(false); }
extern "C" int cellix_extensions_result() { return Extensions::Result(); }
extern "C" void cellix_extensions_close() { Extensions::Close(); }
#ifdef CELLIX_VISUAL
extern "C" void cellix_extensions_confirm_removal() { Extensions::ConfirmRemoval(); }
extern "C" bool cellix_extensions_test(const char *folder) { return Extensions::Exercise(folder); }
extern "C" bool cellix_extensions_done() { return Extensions::Done(); }
#endif
