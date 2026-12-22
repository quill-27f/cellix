// Bootstrap for both the embedded page and the package's renderer check.
// All operations except scheduling the message pump are on the AppKit thread.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <WebKit/WKWebsiteDataStore.h>
#include <crt_externs.h>
#include <atomic>

#include "include/cef_app.h"
#include "include/cef_application_mac.h"
#include "include/cef_browser.h"
#include "include/cef_client.h"
#include "include/wrapper/cef_library_loader.h"

extern "C" void cellix_page_user_event(NSEvent *);
namespace {
bool running;
bool pumping;
dispatch_source_t timer;
std::atomic<bool> scheduled;
BOOL handling;
IMP original;

// Keep the NSApplication and delegate already installed by the windowing
// library. Chromium's nested event loops need to know about sendEvent:.
void InstallEventProtocol() {
  if ([NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return;
  // AppKit may already be observing the application when a person first
  // opens a tab. Changing its isa after KVO has installed its own subclass
  // corrupts the observation info. Install the methods on the application's
  // original class, so observers can come and go without losing the bridge.
  Class app = [NSApp class];
  class_addProtocol(app, @protocol(CefAppProtocol));
  auto encoding = [](SEL selector) {
    return protocol_getMethodDescription(@protocol(CrAppControlProtocol), selector, YES, YES).types;
  };
  class_addMethod(app, @selector(isHandlingSendEvent),
      imp_implementationWithBlock(^BOOL(id) { return handling; }), encoding(@selector(isHandlingSendEvent)));
  class_addMethod(app, @selector(setHandlingSendEvent:),
      imp_implementationWithBlock(^(id, BOOL value) { handling = value; }), encoding(@selector(setHandlingSendEvent:)));
  SEL send = @selector(sendEvent:);
  Method method = class_getInstanceMethod(app, send);
  original = method_getImplementation(method);
  class_replaceMethod(app, send, imp_implementationWithBlock(^(id receiver, NSEvent *event) {
    CefScopedSendingEvent scope;
    cellix_page_user_event(event);
    reinterpret_cast<void(*)(id,SEL,NSEvent*)>(original)(receiver, @selector(sendEvent:), event);
  }), method_getTypeEncoding(method));
}

void Pump() {
  if (!running || pumping) return;
  pumping = true;
  @autoreleasepool {
    CefDoMessageLoopWork();
  }
  pumping = false;
}

class App final : public CefApp, public CefBrowserProcessHandler {
 public:
  explicit App(bool temporary) : temporary_(temporary) {}
  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override { return this; }

  void OnScheduleMessagePumpWork(int64_t delay) override {
    // A repeating timer handles longer waits and work without a callback.
    if (delay >= 33 || scheduled.exchange(true)) return;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, std::max<int64_t>(0, delay) * NSEC_PER_MSEC),
                   dispatch_get_main_queue(), ^{
      scheduled.store(false);
      Pump();
    });
  }

  void OnBeforeCommandLineProcessing(const CefString&, CefRefPtr<CefCommandLine> cmd) override {
    cmd->AppendSwitch("disable-background-networking");
    cmd->AppendSwitch("no-first-run");
    cmd->AppendSwitch("disable-logging");
    cmd->AppendSwitch("disable-breakpad");
    cmd->AppendSwitch("disable-crash-reporter");
    // A workbench can sit for hours with a single page. Avoid a spare
    // renderer and Chromium's bundled background apps. User extensions
    // and their service workers still run in the chosen profile.
    cmd->AppendSwitch("disable-component-extensions-with-background-pages");
    cmd->AppendSwitchWithValue("disable-features", "SpareRendererForSitePerProcess");
    // CDP PNGs are untagged. Use the same sRGB pixel values in previews,
    // agent screenshots and evidence even on a wide-gamut Mac display.
    cmd->AppendSwitchWithValue("force-color-profile", "srgb");
    // Only the disposable package check. Never touch the user's keychain
    // from a test or put a real profile under the mock encryption key.
    if (temporary_) cmd->AppendSwitch("use-mock-keychain");
  }

 private:
  const bool temporary_;
  IMPLEMENT_REFCOUNTING(App);
};

class Check final : public CefClient, public CefDisplayHandler, public CefLifeSpanHandler {
 public:
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  void OnAfterCreated(CefRefPtr<CefBrowser> page) override { browser = page; }
  void OnBeforeClose(CefRefPtr<CefBrowser>) override { browser = nullptr; closed = true; }
  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString& title) override {
    if (title == "Cellix renderer ready") ready = true;
  }
  bool ready = false;
  bool closed = false;
  CefRefPtr<CefBrowser> browser;

 private:
  IMPLEMENT_REFCOUNTING(Check);
};

void WaitFor(const bool& flag, double timeout) {
  const auto deadline = NSProcessInfo.processInfo.systemUptime + timeout;
  while (!flag && NSProcessInfo.processInfo.systemUptime < deadline) {
    @autoreleasepool {
      Pump();
      [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    }
  }
}
}  // namespace

extern "C" bool cellix_chromium_start(const char *root, bool temporary) {
  if (running) return true;
  [NSApplication sharedApplication];
  InstallEventProtocol();
  NSString *frameworks = NSBundle.mainBundle.privateFrameworksPath;
  NSString *path = [frameworks stringByAppendingPathComponent:@"Chromium Embedded Framework.framework"];
  auto executable = [path stringByAppendingPathComponent:@"Chromium Embedded Framework"];
  if (!executable || !cef_load_library(executable.fileSystemRepresentation)) return false;
  NSString *helper = [frameworks stringByAppendingPathComponent:
      @"Cellix Helper.app/Contents/MacOS/Cellix Helper"];
  CefSettings settings;
  CefString(&settings.browser_subprocess_path) = helper.fileSystemRepresentation;
  CefString(&settings.framework_dir_path) = path.fileSystemRepresentation;
  CefString(&settings.root_cache_path) = root;
  // Use Chromium's default profile for local pages and the extension
  // manager. An additional request context starts a second set of helpers.
  CefString(&settings.cache_path) = root;
  settings.persist_session_cookies = true;
  // The runtime and its logs are global, even for incognito contexts.
  settings.log_severity = LOGSEVERITY_DISABLE;
  CefString(&settings.log_file) = "/dev/null";
  settings.command_line_args_disabled = true;
  settings.external_message_pump = true;
  settings.windowless_rendering_enabled = true;
  CefMainArgs args(*_NSGetArgc(), *_NSGetArgv());
  if (!CefInitialize(args, settings, new App(temporary), nullptr)) return false;
  running = true;
  timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
  dispatch_source_set_event_handler(timer, ^{ Pump(); });
  dispatch_source_set_timer(timer, DISPATCH_TIME_NOW, 33 * NSEC_PER_MSEC, NSEC_PER_MSEC);
  dispatch_resume(timer);
  return true;
}

extern "C" int cellix_page_live();
extern "C" void cellix_extensions_close();
extern "C" void cellix_chromium_stop() {
  if (!running) return;
  cellix_extensions_close();
  const auto deadline=NSProcessInfo.processInfo.systemUptime+5;
  while (cellix_page_live() && NSProcessInfo.processInfo.systemUptime<deadline) {
    @autoreleasepool {
      Pump();
      [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    }
  }
  running = false;
  dispatch_source_cancel(timer);
  timer = nil;
  CefShutdown();
}

// Stand up the production runtime, exercise a real renderer, and wait for
// the last page to close before shutting down. Never use a saved profile.
extern "C" bool cellix_chromium_check(const char *temporary) {
  @autoreleasepool {
    if (!cellix_chromium_start(temporary, true)) return false;
    CefRefPtr<Check> check = new Check;
    @autoreleasepool {
      // Drop the AppKit references before waiting for OnBeforeClose.
      NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,480,320)
                      styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
      window.releasedWhenClosed = NO;
      [NSApp finishLaunching];
      CefWindowInfo info;
      info.SetAsChild((__bridge void *)window.contentView, CefRect(0,0,480,320));
      bool started = CefBrowserHost::CreateBrowser(info, check,
          "data:text/html,%3Cscript%3Edocument.title%3D%27Cellix%20renderer%20ready%27%3C%2Fscript%3E",
          CefBrowserSettings(), nullptr, nullptr);
      if (started) WaitFor(check->ready, 15);
      if (check->browser) {
        NSView *child = (__bridge NSView *)check->browser->GetHost()->GetWindowHandle();
        [child removeFromSuperview];
      }
      [window close];
    }
    WaitFor(check->closed, 5);
    const bool success = check->ready && check->closed;
    check = nullptr;
    cellix_chromium_stop();
    return success;
  }
}

// WebKit's store class, set up. `fetchAllDataStoreIdentifiers:` alone doesn't start WebKit:
// it answers on a run loop that is still null, and the process dies (0.39.0 at every launch
// until the marker was there). Making a store starts it; this one keeps nothing on disk.
static Class WebKitStores() API_AVAILABLE(macos(14.0)) {
  NSBundle *kit = [NSBundle bundleWithPath:@"/System/Library/Frameworks/WebKit.framework"];
  if (![kit load]) return nil;
  Class store = NSClassFromString(@"WKWebsiteDataStore");
  (void)[store nonPersistentDataStore];
  return store;
}

// Asks for this app's named stores as the migration does, and deletes none. True once WebKit
// has answered.
extern "C" bool cellix_webkit_answers() {
  @autoreleasepool {
    if (@available(macOS 14.0, *)) {
      Class store = WebKitStores();
      if (!store) return false;
      __block bool answered = false;
      [store fetchAllDataStoreIdentifiers:^(NSArray<NSUUID *> *) { answered = true; }];
      NSDate *end = [NSDate dateWithTimeIntervalSinceNow:20];
      while (!answered && end.timeIntervalSinceNow > 0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
      return answered;
    }
    return true;
  }
}

// Only this app's named stores were used for SSH. The default local
// WebKit store has no identifier. Load the framework only for migration.
extern "C" void cellix_forget_webkit_profiles(const char *marker) {
  @autoreleasepool {
    NSString *file = [NSString stringWithUTF8String:marker];
    void (^done)() = ^{
      [[NSData data] writeToFile:file atomically:YES];
    };
    if (@available(macOS 14.0, *)) {
      Class store = WebKitStores();
      if (!store) return;
      [store fetchAllDataStoreIdentifiers:^(NSArray<NSUUID *> *ids) {
        dispatch_group_t group = dispatch_group_create();
        __block BOOL ok = YES;
        for (NSUUID *key in ids) {
          NSString *text = key.UUIDString;
          if ([text characterAtIndex:14] != '4' || [text characterAtIndex:19] != '8') continue;
          dispatch_group_enter(group);
          [store removeDataStoreForIdentifier:key completionHandler:^(NSError *error) {
            if (error) ok = NO;
            dispatch_group_leave(group);
          }];
        }
        dispatch_group_notify(group, dispatch_get_main_queue(), ^{
          if (ok) done();
        });
      }];
    } else {
      done();
    }
  }
}
