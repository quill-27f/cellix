// An embedded Chromium view belongs to one Rust tab. Only the AppKit thread
// touches Chromium and AppKit. A client survives the tab until OnBeforeClose.
#import <objc/runtime.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <map>
#include <memory>
#include <set>
#import "cursor.h"
#import "actions.h"
#include "extensions.h"
#include "include/cef_browser.h"
#include "include/cef_client.h"
#include "include/cef_devtools_message_observer.h"
#include "include/cef_navigation_entry.h"
#include "include/cef_parser.h"
#include "include/cef_request_context.h"
#include "include/cef_request_context_handler.h"

@interface CellixHistoryChoice : NSObject
@property(nonatomic) NSInteger entry;
@end
@implementation CellixHistoryChoice
- (void)choose:(NSMenuItem *)item {
  self.entry = item.tag;
}
@end

namespace {
NSString *Text(const CefString &s) { return [NSString stringWithUTF8String:s.ToString().c_str()] ?: @""; }
NSString *JSON(id data) {
  NSData *bytes = [NSJSONSerialization dataWithJSONObject:data options:0 error:nil];
  return [[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding] ?: @"{}";
}
NSDictionary *Object(const void *bytes, size_t count) {
  if (!bytes || !count) return @{};
  NSData *data = [NSData dataWithBytesNoCopy:const_cast<void *>(bytes) length:count freeWhenDone:NO];
  id value = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
  return [value isKindOfClass:NSDictionary.class] ? value : nil;
}
NSString *Origin(NSURL *url) {
  NSURLComponents *parts = [NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO];
  parts.path = @"";
  parts.query = nil;
  parts.fragment = nil;
  return parts.string;
}
bool Local(NSURL *url) {
  NSString *host = [url.host.lowercaseString
      stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"[]."]];
  return [host isEqual:@"localhost"] || [host hasSuffix:@".localhost"] || [host hasPrefix:@"::ffff:7f"] ||
         [host hasPrefix:@"127."] || [host isEqual:@"::1"] || [host isEqual:@"::"] ||
         [host isEqual:@"0.0.0.0"];
}
bool Allowed(NSURL *url) {
  return url && !url.user && !url.password && ([url.scheme isEqual:@"https"] || [url.scheme isEqual:@"http"]);
}
class Favicon final : public CefDownloadImageCallback {
 public:
  explicit Favicon(void (^done)(NSString *)) : done_(done) {}
  void OnDownloadImageFinished(const CefString &, int, CefRefPtr<CefImage> image) override {
    if (!image || image->IsEmpty()) return;
    int width = 0, height = 0;
    auto icon = image->GetAsPNG(2.f, true, width, height);
    if (!icon || icon->GetSize() > 65536 || width > 128 || height > 128) return;
    NSMutableData *png = [NSMutableData dataWithLength:icon->GetSize()];
    if (icon->GetData(png.mutableBytes, png.length, 0) == png.length)
      done_([png base64EncodedStringWithOptions:0]);
  }

 private:
  void (^done_)(NSString *);
  IMPLEMENT_REFCOUNTING(Favicon);
};

class Tab;
std::set<Tab *> pages;
size_t frameNumber = 1;
int live = 0;
using Reply = void (^)(NSDictionary *);
using Browser = CefRefPtr<CefBrowser>;
using Frame = CefRefPtr<CefFrame>;

// Rust owns one endpoint per command, dropped or cancelled on takeover,
// close or replacement. The borrowed tab is dereferenced on the main queue
// only after checking cancellation there.
struct Channel {
  explicit Channel(Tab *owner) : page(owner) {}
  Tab *const page;
  std::atomic<bool> stopped{false};
  NSMutableArray *events = nil;
};
using Link = std::shared_ptr<Channel>;
struct Waiting {
  dispatch_semaphore_t ready = dispatch_semaphore_create(0);
  NSString *answer = nil;
};

static NSString *const choose =
    @"((sample)=>{if(globalThis.cellixCancel)globalThis.cellixCancel();"
     "let mark=document.createElement('div');"
     "mark.style.cssText='position:fixed;z-index:2147483647;pointer-events:none;outline:2px solid "
     "#6c94ff;background:#6c94ff26';"
     "document.documentElement.appendChild(mark);"
     "let over=e=>{let "
     "b=e.target.getBoundingClientRect();Object.assign(mark.style,{left:b.x+'px',top:b.y+'px',width:b.width+'"
     "px',height:b.height+'px'})};"
     "let done=e=>{e.preventDefault();e.stopImmediatePropagation();pick(e.target)};"
     "let pick=n=>{let p=[],s=getComputedStyle(n),b=n.getBoundingClientRect();"
     "let "
     "label=(n.getAttribute('aria-label')||n.innerText||n.localName).slice(0,80).trim().replace(/\\s+/g,' ');"
     "while(n&&p.length<7){if(n.id){p.unshift('#'+CSS.escape(n.id));break;}"
     "let a=n.parentElement?[...n.parentElement.children].filter(c=>c.localName==n.localName):[];"
     "p.unshift(n.localName+(a.length>1?':nth-of-type('+(a.indexOf(n)+1)+')':''));n=n.parentElement;}"
     "globalThis.cellixPicked=JSON.stringify({selector:p.join(' > ').slice(0,512),"
     "label,x:b.x/innerWidth,y:b.y/innerHeight,w:b.width/innerWidth,h:b.height/innerHeight,"
     "box:Math.round(b.width)+' × '+Math.round(b.height),font:s.fontSize+' '+s.fontFamily.slice(0,96),"
     "color:s.color,background:s.backgroundColor});globalThis.cellixCancel()};"
     "globalThis.cellixPicked=null;"
     "globalThis.cellixCancel=()=>{removeEventListener('pointermove',over,true);removeEventListener('click',"
     "done,true);mark.remove()};"
     "addEventListener('pointermove',over,true);addEventListener('click',done,true);"
     "if(sample){pick(document.querySelector('#shipment'));return globalThis.cellixPicked}return true})";

Tab *New(NSString *, CefRefPtr<CefRequestContext>);
class Tab final : public CefClient,
                  public CefLifeSpanHandler,
                  public CefCommandHandler,
                  public CefDisplayHandler,
                  public CefLoadHandler,
                  public CefRequestHandler,
                  public CefResourceRequestHandler,
                  public CefFindHandler,
                  public CefJSDialogHandler,
                  public CefDownloadHandler,
                  public CefKeyboardHandler,
                  public CefDevToolsMessageObserver {
 public:
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefFindHandler> GetFindHandler() override { return this; }
  CefRefPtr<CefJSDialogHandler> GetJSDialogHandler() override { return this; }
  CefRefPtr<CefDownloadHandler> GetDownloadHandler() override { return this; }
  CefRefPtr<CefKeyboardHandler> GetKeyboardHandler() override { return this; }
  // Extension actions need Chrome's own tab model. The user can opt
  // into it for local tabs. Guest contexts never share that tab model.
  bool actions = false;
  CellixChromeClip *clip = nil;
  CefRefPtr<CefCommandHandler> GetCommandHandler() override { return actions ? this : nullptr; }
  bool OnChromeCommand(Browser, int command, cef_window_open_disposition_t) override {
    if (command == IDC_MANAGE_EXTENSIONS) {
      Extensions::Open();
      return true;
    }
    // Cellix owns tab, window, profile and address changes.
    return command != IDC_CLOSE_WINDOW && command != IDC_CLOSE_TAB && command != IDC_RELOAD &&
           command != IDC_BACK && command != IDC_FORWARD && command != IDC_STOP &&
           command != IDC_PRINT && command != IDC_ZOOM_PLUS && command != IDC_ZOOM_MINUS &&
           command != IDC_ZOOM_NORMAL;
  }

  Browser browser;
  Tab *child = nullptr;
  int opening = -1;
  CefRefPtr<CefRegistration> observer;
  CefRefPtr<CefRequestContext> context;
  NSView *container = nil;
  CellixAgentCursor *cursor = nil;
  bool driving = false, human = false, motion = true;

  void ClearCursor() {
    [cursor removeFromSuperview];
    cursor = nil;
  }

  void Indicate(NSString *method, NSDictionary *args) {
    if (!driving || human || !browser || !container) return;
    bool mouse = [method isEqual:@"Input.dispatchMouseEvent"];
    bool field = [method isEqual:@"Cellix.field"];
    if (!mouse && !field) return;
    if (!cursor) {
      NSView *host = actions ? clip.chrome : container;
      if (!host) return;
      NSRect rect = actions ? [host convertRect:clip.page fromView:nil] : host.bounds;
      cursor = [[CellixAgentCursor alloc] initWithFrame:rect];
      [host addSubview:cursor positioned:NSWindowAbove relativeTo:nil];
    }
    cursor.motion = motion;
    // CDP input uses CSS pixels. NSView coordinates are points, independent
    // of the display's backing scale and Desktop's own UI size.
    double scale = std::pow(1.2, browser->GetHost()->GetZoomLevel());
    if (mouse) {
      NSPoint point = NSMakePoint([args[@"x"] doubleValue] * scale, [args[@"y"] doubleValue] * scale);
      [cursor moveTo:point click:[args[@"type"] isEqual:@"mousePressed"]];
    } else {
      NSArray *box = args[@"box"];
      if (box.count != 4) return;
      double x = [box[0] doubleValue], y = [box[1] doubleValue];
      [cursor highlight:NSMakeRect(x * scale, y * scale, ([box[2] doubleValue] - x) * scale,
                                   ([box[3] doubleValue] - y) * scale)];
    }
  }
  NSString *title = nil, *url = nil, *next = nil, *failure = nil, *shortcut = nil, *popup = nil,
           *redirect = nil;
  NSString *bridge = nil;
  bool installed = false, firstDocument = false;
  bool UpdateProxy();
  NSString *iconURL = nil, *icon = nil;
  NSString *image = nil, *imageURL = nil, *element = nil, *download = nil, *profile = nil;
  NSMutableArray *lines = [NSMutableArray array], *network = [NSMutableArray array];
  NSNumber *found = nil;
  int matches = 0, ordinal = 0;
  int generation = 0, serial = 0;
  size_t seen = 0;
  double progress = 0;
  bool closing = false, closed = false, pending = false, loading = false, preview = false, saving = false;
  bool back = false, forward = false, picking = false, querying = false, tools = false, sample = false;
  std::map<int, Reply> callbacks;
  Link channel;

  void Cancel() {
    if (channel) {
      channel->stopped = true;
      channel.reset();
    }
  }
  void Request(NSString *method, NSDictionary *params, Reply callback) {
    if (!browser || closing) {
      if (callback) callback(nil);
      return;
    }
    auto parsed = CefParseJSON(JSON(params).UTF8String, JSON_PARSER_RFC);
    int id = ++serial;
    if (callback) callbacks.emplace(id, callback);
    if (!parsed ||
        !browser->GetHost()->ExecuteDevToolsMethod(id, method.UTF8String, parsed->GetDictionary())) {
      callbacks.erase(id);
      if (callback) callback(nil);
    }
  }
  void OnDevToolsMethodResult(Browser, int id, bool ok, const void *bytes, size_t size) override {
    auto entry = callbacks.extract(id);
    if (!entry) return;
    Reply callback = entry.mapped();
    NSDictionary *response = ok ? Object(bytes, size) : nil;
    // Calling back into Chromium in its observer would re-enter its list.
    CefRefPtr<Tab> hold = this;
    dispatch_async(dispatch_get_main_queue(), ^{
      if (!hold->closing) callback(response);
    });
  }
#ifdef CELLIX_VISUAL
  bool storeScript = false, missFirstFrame = false;
  bool cookiesLast = false, holdFinal = false;
  NSArray *heldCookies = nil;
#endif
  void OnDevToolsEvent(Browser, const CefString &method, const void *bytes, size_t size) override {
#ifdef CELLIX_VISUAL
    if (method == "Debugger.scriptParsed" &&
        [Object(bytes,size)[@"url"] isEqual:@"chrome-extension://cbjddaobmdfhbfgdgjocbhklpmclcboe/content.js"])
      storeScript = true;
#endif
    if (channel && channel->events && channel->events.count < 1024 && size < 65536 &&
        (method == "Runtime.executionContextCreated" || method == "Runtime.consoleAPICalled" ||
         method == "Runtime.exceptionThrown" || method == "Log.entryAdded")) {
      [channel->events addObject:@{@"method" : Text(method), @"params" : Object(bytes, size) ?: @{}}];
    }
    if (remote && (method.ToString().starts_with("DOMStorage.") || method == "Storage.indexedDBContentUpdated" ||
                   method == "Storage.indexedDBListUpdated")) storageChanged = true;
    if (remote && method == "Fetch.requestPaused") {
      NSDictionary *event = Object(bytes, size);
      CefRefPtr<Tab> hold = this;
      dispatch_async(dispatch_get_main_queue(), ^{
        if (!hold->closing) hold->Response(event);
      });
    }
    if (method == "Network.responseReceived") {
      NSDictionary *r = Object(bytes, size)[@"response"];
      NSURL *address = [NSURL URLWithString:r[@"url"]];
      if (!Allowed(address)) return;
      if (network.count >= 100) [network removeObjectAtIndex:0];
      [network addObject:[NSString stringWithFormat:@"%@  %@", r[@"status"], address.path ?: @"/"]];
    }
  }
  // Private DevTools requests only. The agent input channel cannot read
  // or set a profile. Restore before loading even the first real URL.
  NSArray *initialCookies = nil, *savedCookies = nil;
  bool freshContext = false, readingCookies = false, cleared = false;

  void Ready() {
    installed = true;
    if (next) {
      auto address = next;
      next = nil;
      Navigate(address);
    }
  }

  void Restore() {
    if (!initialCookies.count) {
      Ready();
      return;
    }
    NSMutableArray *cookies = [NSMutableArray array];
    for (id value in initialCookies) {
      if (![value isKindOfClass:NSDictionary.class]) continue;
      NSMutableDictionary *cookie = [value mutableCopy];
      // CDP returns -1 for session cookies. Omitting expires recreates
      // them as session cookies instead of expiring them on arrival.
      if ([cookie[@"session"] respondsToSelector:@selector(boolValue)] && [cookie[@"session"] boolValue])
        [cookie removeObjectForKey:@"expires"];
      [cookie removeObjectsForKeys:@[@"size", @"session", @"partitionKeyOpaque", @"sourcePort"]];
      [cookies addObject:cookie];
    }
    initialCookies = nil;
    Request(@"Network.setCookies", @{@"cookies" : cookies}, ^(NSDictionary *result) {
      if (!result) {
        failure = @"Could not restore remote cookies. Clear browsing data to start again.";
        return;
      }
      Ready();
    });
  }

  void ReadCookies() {
    // Network.getAllCookies follows this tab’s context. Storage.getCookies
    // without an explicit context ID would read the default profile.
    // Read both in parallel so a slow cookie service cannot consume
    // the close deadline before the renderer gets its first request.
    if (!remote || !installed || !browser || closing || cleared) return;
    ReadStorage();
    if (readingCookies) return;
    readingCookies = true;
    Request(@"Network.getAllCookies", @{}, ^(NSDictionary *result) {
#ifdef CELLIX_VISUAL
      if (cookiesLast && !savedStorage && [result[@"cookies"] isKindOfClass:NSArray.class]) {
        heldCookies = result[@"cookies"];
        cookiesLast = false;
        return;
      }
#endif
      if ([result[@"cookies"] isKindOfClass:NSArray.class]) savedCookies = result[@"cookies"];
      readingCookies = false;
    });
  }

  // Page-local storage is sampled in a separate world. The website cannot
  // replace our IndexedDB methods or inspect the restore program.
  NSString *storageScript = nil, *storageSeed = nil, *seedID = nil;
  NSDictionary *savedStorage = nil;
  bool storageChanged = true, readingStorage = false, finalRead = false;

  void StorageRead(bool retry = false) {
    readingStorage = false;
    if (retry) storageChanged = true;
#ifdef CELLIX_VISUAL
    if (heldCookies) {
      savedCookies = heldCookies;
      heldCookies = nil;
      readingCookies = false;
    }
#endif
  }

  void ReadStorage() {
    if (readingStorage || !storageScript || !storageChanged || !Allowed([NSURL URLWithString:url]))
      return;
    int stamp = generation;
    readingStorage = true;
    storageChanged = false;
    NSString *source = url;
    Request(@"Page.getFrameTree", @{}, ^(NSDictionary *tree) {
      NSString *frame = tree[@"frameTree"][@"frame"][@"id"];
      if (!frame || stamp != generation) return StorageRead(true);
      Request(@"Page.createIsolatedWorld", @{@"frameId" : frame, @"worldName" : @"Cellix session"},
              ^(NSDictionary *world) {
        NSNumber *cid = world[@"executionContextId"];
        if (!cid || stamp != generation) return StorageRead(true);
        Request(@"Runtime.evaluate",
                @{@"expression" : [storageScript stringByAppendingString:@"()"],
                  @"contextId" : cid, @"awaitPromise" : @YES, @"returnByValue" : @YES},
                ^(NSDictionary *result) {
          id value = result[@"result"][@"value"];
          bool ok = stamp == generation && [value isKindOfClass:NSDictionary.class];
          if (ok) savedStorage = @{@"url" : source, @"data" : value};
          // A structured clone we cannot serialize will not become
          // portable by rereading it on every tick. Wait for a change.
          StorageRead(!result || stamp != generation);
        });
      });
    });
  }

  void Load(NSString *address) {
    if (!storageSeed || !remote) {
      browser->GetMainFrame()->LoadURL(address.UTF8String);
      return;
    }
    NSString *seed = storageSeed;
    storageSeed = nil;
    Request(@"Page.addScriptToEvaluateOnNewDocument",
            @{@"source" : seed, @"worldName" : @"Cellix session"}, ^(NSDictionary *reply) {
      seedID = reply[@"identifier"];
      if (!seedID) {
        failure = @"Could not restore remote site storage";
        return;
      }
      browser->GetMainFrame()->LoadURL(address.UTF8String);
    });
  }

  void Navigate(NSString *address) {
    Cancel();
    loading = true;
    progress = 0;
    failure = nil;
    if (!browser || (remote && !installed)) {
      next = address;
      return;
    }
    // The initial about:blank can still finish after LoadURL is queued.
    // It isn't the page for which the agent requested permission.
    firstDocument = !url.length || [url isEqual:@"about:blank"];
    Load(address);
  }
  void OnAfterCreated(Browser b) override {
    if (browser || closed) {
      b->GetHost()->CloseBrowser(true);
      return;
    }
    browser = b;
    pending = false;
    if (closing) {
      Detach();
      return;
    }
    if (actions) {
      // The window handle becomes available after OnAfterCreated.
      // Attach on the next AppKit turn even if the workspace is idle.
      CefRefPtr<Tab> hold = this;
      dispatch_async(dispatch_get_main_queue(), ^{
        if (hold->browser && !hold->closing) hold->AttachActions();
      });
    }
    observer = b->GetHost()->AddDevToolsMessageObserver(this);
    Request(@"Network.enable", @{}, nil);
    if (remote) {
      if (!UpdateProxy()) {
        failure = @"Could not isolate SSH preview ports.";
        return;
      }
      if (!bridge) {
        failure = @"No SSH preview bridge.";
        return;
      }
      Request(@"Page.enable", @{}, nil);
      Request(@"DOMStorage.enable", @{}, nil);
      Request(@"Fetch.enable", @{@"patterns" : @[
        @{@"resourceType" : @"Document", @"requestStage" : @"Response"},
        @{@"resourceType" : @"Other", @"requestStage" : @"Response"}
      ]}, nil);
      Request(@"Page.addScriptToEvaluateOnNewDocument", @{@"source" : bridge}, ^(NSDictionary *result) {
        if (!result) {
          failure = @"Could not isolate SSH preview ports.";
          return;
        }
        Restore();
      });
    } else if (next) {
      Navigate(next);
      next = nil;
    }
  }
  void AttachActions() {
    [clip attach:(__bridge NSView *)browser->GetHost()->GetWindowHandle()];
    if (container.hidden) [clip hide];
    else [clip place];
  }
  void Detach() {
    @autoreleasepool {
      if (browser) {
        if (actions) {
          [clip detach];
          browser->GetHost()->CloseBrowser(true);
        } else {
          NSView *view = (__bridge NSView *)browser->GetHost()->GetWindowHandle();
          [view removeFromSuperview];
        }
      }
      [container removeFromSuperview];
      container = nil;
    }
  }
  void Close() {
    closing = true;
    ClearCursor();
    if (child) {
      pages.erase(child);
      child->Close();
      child->Release();
      child = nullptr;
    }
    Cancel();
    Resolve(nil);
    callbacks.clear();
    observer = nullptr;
    // CreateBrowser retains the parent NSView pointer until OnAfterCreated.
    if (!pending) Detach();
  }
  void OnBeforeClose(Browser b) override {
    if (!browser || !b->IsSame(browser)) return;
    [clip detach];
    Cancel();
    Resolve(nil);
    callbacks.clear();
    observer = nullptr;
    browser = nullptr;
    closed = true;
    --live;
  }
  // Embed a real popup so its opener relationship and profile survive.
  // Never let Chromium close the workspace's parent NSWindow.
  bool DoClose(Browser b) override {
    if (!browser || !b->IsSame(browser)) return false;
    closed = true;
    return !actions;
  }
  bool OnBeforePopup(Browser, Frame, int id, const CefString &destination, const CefString &,
                     WindowOpenDisposition, bool gesture, const CefPopupFeatures &, CefWindowInfo &info,
                     CefRefPtr<CefClient> &client, CefBrowserSettings &, CefRefPtr<CefDictionaryValue> &,
                     bool *) override {
    NSURL *target = [NSURL URLWithString:Text(destination)];
    if (!gesture || child || closing || retired || !container.superview || !Allowed(target)) return true;
    if (remote && Local(target) && !Forwarded(target)) {
      popup = Text(destination);
      return true;
    }
    child = New(profile, context);
    child->ports = ports;
    child->bridge = bridge;
    if (actions) {
      child->actions = true;
      child->clip = [[CellixChromeClip alloc] initWithFrame:container.frame];
      child->container = child->clip;
    } else {
      child->container = [[NSView alloc] initWithFrame:container.frame];
    }
    [container.superview addSubview:child->container];
    child->container.hidden = YES;
    auto size = container.bounds.size;
    if (!actions) {
      info.SetAsChild((__bridge void *)child->container, CefRect(0, 0, (int)size.width, (int)size.height));
      info.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    }
    client = child;
    opening = id;
    child->pending = true;
    ++live;
    return false;
  }
  void OnBeforePopupAborted(Browser, int id) override {
    if (id != opening || !child) return;
    pages.erase(child);
    child->pending = false;
    child->Close();
    child->Release();
    child = nullptr;
    --live;
  }
  bool OnOpenURLFromTab(Browser, Frame, const CefString &destination, WindowOpenDisposition,
                        bool gesture) override {
    if (gesture && Allowed([NSURL URLWithString:Text(destination)])) popup = Text(destination);
    return true;
  }
  void OnAddressChange(Browser, Frame f, const CefString &location) override {
    if (f->IsMain()) url = sample ? @"https://orchard.example/harvest" : Text(location);
  }
  void OnFaviconURLChange(Browser b, const std::vector<CefString> &urls) override {
    if (closing || urls.empty()) return;
    NSString *source = Text(urls.front());
    if ([iconURL isEqual:source]) return;
    NSURL *target = [NSURL URLWithString:source];
    if (![source hasPrefix:@"data:image/"] &&
        (!Allowed(target) || (remote && Local(target) && !Forwarded(target))))
      return;
    iconURL = source;
    int stamp = generation;
    CefRefPtr<Tab> hold = this;
    b->GetHost()->DownloadImage(
        urls.front(), true, 32, false, new Favicon(^(NSString *png) {
          if (!hold->closing && stamp == hold->generation && [source isEqual:hold->iconURL]) hold->icon = png;
        }));
  }
  void OnTitleChange(Browser, const CefString &value) override { title = Text(value); }
  void OnLoadingProgressChange(Browser, double value) override { progress = value; }
  void OnLoadingStateChange(Browser, bool busy, bool canBack, bool canForward) override {
    loading = busy;
    back = canBack;
    forward = canForward;
  }
  void OnLoadStart(Browser, Frame f, TransitionType) override {
    if (!f->IsMain()) return;
    Cancel();
    if (f->GetURL() != "about:blank") firstDocument = false;
    ClearCursor();
    generation++;
    if (remote) {
      storageChanged = true;
      if (seedID && f->GetURL() != "about:blank") {
        Request(@"Page.removeScriptToEvaluateOnNewDocument", @{@"identifier" : seedID}, nil);
        seedID = nil;
      }
      NSURL *address = [NSURL URLWithString:Text(f->GetURL())];
      if (Allowed(address)) {
        Request(@"Storage.trackIndexedDBForOrigin", @{@"origin" : Origin(address)}, nil);
      }
    }
    iconURL = nil;
    icon = @"";
    found = nil;
    picking = false;
    element = nil;
    [lines removeAllObjects];
    [network removeAllObjects];
  }
  void OnLoadEnd(Browser, Frame frame, int) override {
    if (!frame->IsMain()) return;
    // Keep an initial snapshot even when a short-lived workspace closes
    // before its first periodic checkpoint. The final read still resamples.
    if (remote && Allowed([NSURL URLWithString:Text(frame->GetURL())])) ReadCookies();
#ifdef CELLIX_VISUAL
    if (!sample || ![Text(frame->GetURL()) hasPrefix:@"data:"]) return;
    fprintf(stderr, "Browser scene loaded the page, selecting the shipment\n");
    picking = true;
    Pick([choose stringByAppendingString:@"(true)"]);
#endif
  }
  void OnLoadError(Browser, Frame f, ErrorCode code, const CefString &reason,
                   const CefString &location) override {
    if (!f->IsMain() || code == ERR_ABORTED) return;
    firstDocument = false;
    url = Text(location);
    NSString *detail = Text(reason);
    if ([detail containsString:@"ERR_CERT_"]) {
      failure = [NSString stringWithFormat:@"The site’s certificate could not be verified (%@). Check the "
                                           @"address and the certificate on this Mac.",
                                           detail];
    } else
      failure = detail;
  }
  void OnRenderProcessTerminated(Browser, TerminationStatus, int, const CefString &) override {
    Cancel();
    failure = @"The page stopped responding. Reload it to continue.";
  }
  void OnFindResult(Browser, int, int count, const CefRect &, int active, bool final) override {
    if (count >= 0) matches = count;
    if (active >= 0) ordinal = active;
    if (final) found = @(matches > 0);
  }

  void History(int direction) {
    NSPoint location = NSEvent.mouseLocation;
    int stamp = generation;
    Request(@"Page.getNavigationHistory", @{}, ^(NSDictionary *history) {
      if (!history || generation != stamp || !browser || container.hidden) return;
      NSMenu *menu = [NSMenu new];
      CellixHistoryChoice *choice = [CellixHistoryChoice new];
      choice.entry = -1;
      NSArray *entries = history[@"entries"];
      int index = [history[@"currentIndex"] intValue] + direction;
      for (; index >= 0 && index < (int)entries.count && menu.numberOfItems < 20; index += direction) {
        NSDictionary *entry = entries[index];
        NSURL *address = [NSURL URLWithString:entry[@"url"]];
        if (!Allowed(address)) continue;
        NSString *name = entry[@"title"];
        if (!name.length) name = address.host;
        if (name.length > 60) name = [[name substringToIndex:59] stringByAppendingString:@"…"];
        NSMenuItem *item = [menu addItemWithTitle:name action:@selector(choose:) keyEquivalent:@""];
        item.target = choice;
        item.tag = [entry[@"id"] integerValue];
      }
      if (!menu.numberOfItems) return;
      [menu popUpMenuPositioningItem:nil atLocation:location inView:nil];
      if (!closing && browser && generation == stamp && choice.entry >= 0)
        Request(@"Page.navigateToHistoryEntry", @{@"entryId" : @(choice.entry)}, nil);
    });
  }
  bool OnConsoleMessage(Browser, cef_log_severity_t level, const CefString &message, const CefString &,
                        int) override {
    if (lines.count >= 100) [lines removeObjectAtIndex:0];
    NSString *text = Text(message);
    if (text.length > 512) text = [text substringToIndex:512];
    [lines addObject:@{
      @"level" : level >= LOGSEVERITY_ERROR ? @"error"
      : level == LOGSEVERITY_WARNING        ? @"warn"
                                            : @"info",
      @"text" : text
    }];
    return true;
  }
  bool OnPreKeyEvent(Browser b, const CefKeyEvent &key, CefEventHandle event, bool *) override {
    if (!event || (key.type != KEYEVENT_RAWKEYDOWN && key.type != KEYEVENT_KEYDOWN)) return false;
    NSEvent *e = (__bridge NSEvent *)event;
    auto mods = e.modifierFlags;
    if (!(mods & NSEventModifierFlagCommand) ||
        (mods & (NSEventModifierFlagControl | NSEventModifierFlagOption)))
      return false;
    NSString *letter = e.charactersIgnoringModifiers.lowercaseString;
    if ([letter isEqual:@"r"]) {
      if (mods & NSEventModifierFlagShift)
        b->ReloadIgnoreCache();
      else
        b->Reload();
      return true;
    }
    if ([letter isEqual:@"p"]) {
      b->GetHost()->Print();
      return true;
    }
    if ([letter isEqual:@"["]) {
      b->GoBack();
      return true;
    }
    if ([letter isEqual:@"]"]) {
      b->GoForward();
      return true;
    }
    if ([letter isEqual:@"g"] && (mods & NSEventModifierFlagShift)) {
      shortcut = @"previous";
      return true;
    }
    NSDictionary *keys = @{
      @"l" : @"location",
      @"t" : @"new",
      @"w" : @"close",
      @"f" : @"find",
      @"g" : @"next",
      @"=" : @"plus",
      @"+" : @"plus",
      @"-" : @"minus",
      @"0" : @"reset"
    };
    shortcut = (mods & NSEventModifierFlagShift) && [letter isEqual:@"b"] ? @"hide" : keys[letter];
    return shortcut != nil;
  }
  // Intercept the original response before Chromium hands it to its
  // on-disk download manager. Never reissue a signed URL or repeat a POST.
  NSString *pausedDownload = nil, *bodyStream = nil, *macDownload = nil;
  NSDictionary *transfer = nil;
  bool endOfFile = false;

  void FinishDownload(NSString *message) {
    if (bodyStream) Request(@"IO.close", @{@"handle" : bodyStream}, nil);
    if (pausedDownload)
      Request(@"Fetch.failRequest", @{@"requestId" : pausedDownload, @"errorReason" : @"Aborted"}, nil);
    bodyStream = nil;
    pausedDownload = nil;
    transfer = nil;
    endOfFile = false;
    download = message;
  }

  void ReadDownload() {
    if (!bodyStream) return;
    if (endOfFile) {
      transfer = @{@"finish" : @YES};
      return;
    }
    Request(@"IO.read", @{@"handle" : bodyStream, @"size" : @(128 * 1024)}, ^(NSDictionary *part) {
      NSString *data = part[@"data"];
      if (!data) {
        transfer = @{@"cancel" : @YES};
        return;
      }
      endOfFile = [part[@"eof"] boolValue];
      if (!data.length) {
        ReadDownload();
        return;
      }
      if (![part[@"base64Encoded"] boolValue])
        data = [[data dataUsingEncoding:NSUTF8StringEncoding] base64EncodedStringWithOptions:0];
      transfer = @{@"chunk" : data};
    });
  }

  void Response(NSDictionary *event) {
    NSString *requestID = event[@"requestId"];
    if (!requestID) return;
    NSString *url = event[@"request"][@"url"];
    NSMutableDictionary *headers = [NSMutableDictionary dictionary];
    for (NSDictionary *entry in event[@"responseHeaders"])
      headers[[entry[@"name"] lowercaseString]] = entry[@"value"];
    NSString *disposition = [headers[@"content-disposition"] lowercaseString];
    NSString *type = [headers[@"content-type"] lowercaseString];
    if (![disposition hasPrefix:@"attachment"] && ![type hasPrefix:@"application/octet-stream"]) {
      Request(@"Fetch.continueRequest", @{@"requestId" : requestID}, nil);
      return;
    }
    if (pausedDownload || !container.window || container.hidden) {
      Request(@"Fetch.failRequest", @{@"requestId" : requestID, @"errorReason" : @"Aborted"}, nil);
      download = @"Open the tab and retry the download";
      return;
    }
    pausedDownload = requestID;
    NSHTTPURLResponse *response = [[NSHTTPURLResponse alloc] initWithURL:[NSURL URLWithString:url]
        statusCode:[event[@"responseStatusCode"] integerValue] HTTPVersion:@"HTTP/1.1" headerFields:headers];
    NSString *name = response.suggestedFilename.lastPathComponent ?: @"download";
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"Save to Downloads on the remote machine?";
    alert.informativeText = name;
    [alert addButtonWithTitle:@"Save on remote"];
    [alert addButtonWithTitle:@"Cancel"];
    [alert addButtonWithTitle:@"Save to this Mac"];
    CefRefPtr<Tab> hold = this;
    void (^choose)(NSModalResponse) = ^(NSModalResponse result) {
      if (hold->closing) return;
      if (result == NSAlertThirdButtonReturn) {
        hold->macDownload = url;
        hold->pausedDownload = nil;
        hold->Request(@"Fetch.continueRequest", @{@"requestId" : requestID}, nil);
      } else if (result == NSAlertFirstButtonReturn) {
        hold->download = @"Saving on the remote machine…";
        hold->Request(@"Fetch.takeResponseBodyAsStream", @{@"requestId" : requestID}, ^(NSDictionary *reply) {
          hold->bodyStream = reply[@"stream"];
          if (hold->bodyStream)
            hold->transfer = @{@"name" : name};
          else
            hold->FinishDownload(@"Could not read the download");
        });
      } else {
        hold->FinishDownload(@"Download cancelled");
      }
    };
#ifdef CELLIX_VISUAL
    if (autoSaveFixture) {
      choose(NSAlertFirstButtonReturn);
      return;
    }
#endif
    [alert beginSheetModalForWindow:container.window completionHandler:choose];
  }

#ifdef CELLIX_VISUAL
  bool autoSaveFixture = false;
#endif

  // The Web Store's own "Add to Chrome" button runs Chromium's installer, which downloads the
  // extension's package through here: a save panel, then an install Cellix never reviewed.
  // The package is never kept. The id goes to Cellix's own review, which shows the permissions
  // and asks the person once; an agent's press, in a tab it drives, opens nothing.
  static NSString *ExtensionPackage(CefRefPtr<CefDownloadItem> item, const CefString &name) {
    NSString *url = Text(item->GetURL()), *file = Text(name).lowercaseString;
    NSString *mime = Text(item->GetMimeType()).lowercaseString;
    bool package = [mime isEqual:@"application/x-chrome-extension"] || [file hasSuffix:@".crx"] ||
                   [url containsString:@"/service/update2/crx"];
    if (!package) return nil;
    NSString *plain = [url stringByRemovingPercentEncoding] ?: url;
    NSRange found = [plain rangeOfString:@"[a-p]{32}" options:NSRegularExpressionSearch];
    return found.location == NSNotFound ? @"" : [plain substringWithRange:found];
  }
  NSString *storeInstall = nil;

  bool OnBeforeDownload(Browser, CefRefPtr<CefDownloadItem> item, const CefString &name,
                        CefRefPtr<CefBeforeDownloadCallback> callback) override {
    if (NSString *which = ExtensionPackage(item, name)) {
      // Not continuing the callback cancels the download.
      if (remote) {
        download = @"Extensions install from a local workspace.";
      } else if (driving && !human) {
        download = @"An agent can't install extensions. Use Install in Extensions.";
      } else if (which.length) {
        storeInstall = which;
        download = nil;
      } else {
        download = @"Cellix couldn't tell which extension this was. Paste its link in Extensions.";
      }
      return true;
    }
    if (remote) {
      if (![macDownload isEqual:Text(item->GetURL())]) {
        download = @"This file could not be transferred to the remote machine.";
        return true;
      }
      macDownload = nil;
    }
    if (container.hidden || !container.window || closing) return false;
    download = @"Starting download…";
    callback->Continue(Text(name).lastPathComponent.UTF8String, true);
    return true;
  }
  void OnDownloadUpdated(Browser, CefRefPtr<CefDownloadItem> item,
                         CefRefPtr<CefDownloadItemCallback>) override {
    download = item->IsComplete()     ? @"Download complete"
               : item->IsInProgress() ? @"Downloading…"
                                      : @"Download stopped";
  }

  // Never send an unforwarded loopback request to the Mac. Resolve a new
  // origin through the existing workspace control socket before continuing
  // the request. Chromium still owns the request, TLS and CORS.
  bool remote = false;
  NSSet *ports = nil;
  std::atomic<bool> retired{false};
  void Retire() {
    // The final read needs the renderer and the request context, never
    // network access to a port which may already have been reassigned.
    if (!remote || retired.exchange(true)) return;
    if (child) child->Retire();
    Cancel();
    Resolve(nil);
    ports = nil;
    UpdateProxy();
  }
  NSMutableArray *resources = [NSMutableArray array];
  std::shared_ptr<Tab *> waitingForPort;
  bool Forwarded(NSURL *u) {
    NSString *host = u.host.lowercaseString;
    if ([host isEqual:@"::1"]) host = @"[::1]";
    return u.port && [ports containsObject:[NSString stringWithFormat:@"%@:%@", host, u.port]];
  }
  bool OnBeforeBrowse(Browser, Frame frame, CefRefPtr<CefRequest> request, bool, bool) override {
    if (retired) return true;
    NSURL *target = [NSURL URLWithString:Text(request->GetURL())];
    if ([target.absoluteString isEqual:@"about:blank"] || (sample && [target.scheme isEqual:@"data"]))
      return false;
    if (!Allowed(target)) return true;
    if (remote && frame->IsMain() && Local(target) && !Forwarded(target)) {
      redirect = target.absoluteString;
      return true;
    }
    return false;
  }
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(Browser, Frame, CefRefPtr<CefRequest>, bool,
                                                                 bool, const CefString &, bool &) override {
    return remote ? this : nullptr;
  }
  ReturnValue OnBeforeResourceLoad(Browser, Frame, CefRefPtr<CefRequest> request,
                                   CefRefPtr<CefCallback> callback) override {
    @autoreleasepool {
      NSURL *target = [NSURL URLWithString:Text(request->GetURL())];
      if (retired) return RV_CANCEL;
      if (!Local(target)) return RV_CONTINUE;
      if (!Allowed(target)) return RV_CANCEL;
      CefRefPtr<Tab> hold = this;
      dispatch_async(dispatch_get_main_queue(), ^{
        if (hold->closing) {
          callback->Cancel();
          return;
        }
        if (hold->Forwarded(target)) {
          callback->Continue();
          return;
        }
        callback->Cancel();
      });
      return RV_CONTINUE_ASYNC;
    }
  }
  bool OnJSDialog(Browser b, const CefString &source, JSDialogType type, const CefString &message,
                  const CefString &input, CefRefPtr<CefJSDialogCallback> callback, bool &) override {
    if (!remote || type != JSDIALOGTYPE_PROMPT || message != "Cellix SSH port") return false;
    NSURL *from = [NSURL URLWithString:Text(source)];
    NSURL *top = [NSURL URLWithString:Text(b->GetMainFrame()->GetURL())];
    NSURL *dest = [NSURL URLWithString:Text(input)];
    if (closing || !Forwarded(top) || ![Origin(top) isEqual:Origin(from)] || !Allowed(dest) || !Local(dest) ||
        ![Origin(dest) isEqual:Text(input)] || resources.count) {
      callback->Continue(false, "");
      return true;
    }
    int stamp = generation;
    void (^resume)(NSString *) = ^(NSString *address) {
      bool ok = address.length && stamp == generation && Forwarded([NSURL URLWithString:address]);
      callback->Continue(ok, ok ? address.UTF8String : "");
    };
    [resources addObject:@{@"origin" : Origin(dest), @"resume" : resume}];
    // Only the main queue can destroy the tab or resolve a prompt. The
    // timeout must not keep Chromium callbacks alive through shutdown.
    waitingForPort = std::make_shared<Tab *>(this);
    std::weak_ptr<Tab *> waiting = waitingForPort;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 7 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
      if (auto tab = waiting.lock()) (*tab)->Resolve(nil);
    });
    return true;
  }
  void Resolve(NSString *address) {
    waitingForPort.reset();
    while (resources.count) {
      void (^resume)(NSString *) = resources.firstObject[@"resume"];
      [resources removeObjectAtIndex:0];
      resume(address);
      if (address) return;
    }
  }

  void Snapshot(bool small) {
    if (saving || !browser) return;
    int stamp = generation;
    saving = true;
    Request(
        @"Page.captureScreenshot",
        @{@"format" : @"png",
          @"fromSurface" : @YES},
        ^(NSDictionary *r) {
          saving = false;
          if (stamp != generation) return;
          NSString *data = r[@"data"];
          if (!data.length || data.length > 12 * 1024 * 1024) {
            failure = @"Could not capture this page.";
            return;
          }
          preview = small;
          imageURL = url;
          image = data;
        });
  }
  void Pick(NSString *expression) {
    querying = true;
    int stamp = generation;
    Request(@"Page.getFrameTree", @{}, ^(NSDictionary *r) {
      NSString *frame = r[@"frameTree"][@"frame"][@"id"];
#ifdef CELLIX_VISUAL
      // The inspector fixture can exercise a frame tree that Chromium
      // hasn't populated yet, without disrupting any other request.
      if (sample && missFirstFrame) {
        missFirstFrame = false;
        frame = nil;
      }
#endif
      if (!frame || stamp != generation) {
        querying = false;
        return;
      }
      Request(@"Page.createIsolatedWorld", @{@"frameId" : frame, @"worldName" : @"Cellix selection"},
              ^(NSDictionary *world) {
                NSNumber *cid = world[@"executionContextId"];
                if (!cid || stamp != generation) {
                  querying = false;
                  return;
                }
                Request(
                    @"Runtime.evaluate",
                    @{@"expression" : expression,
                      @"contextId" : cid,
                      @"returnByValue" : @YES},
                    ^(NSDictionary *result) {
                      querying = false;
                      id value = result[@"result"][@"value"];
                      if (stamp == generation && picking && [value isKindOfClass:NSString.class]) {
                        element = value;
                        picking = false;
                      }
                    });
              });
    });
  }
  bool Secure() {
    if (!browser || loading) return false;
    auto entry = browser->GetHost()->GetVisibleNavigationEntry();
    if (!entry || !entry->IsValid()) return false;
    auto status = entry->GetSSLStatus();
    return status && status->IsSecureConnection() && !status->GetCertStatus() &&
           status->GetContentStatus() == SSL_CONTENT_NORMAL_CONTENT;
  }

 private:
  IMPLEMENT_REFCOUNTING(Tab);
};

// A worker's WebSocket bypasses both window scripts and Chromium's
// resource callback. At the profile network layer subtract loopback from
// direct routes, then restore only ports owned by this profile's tunnels.
// The remaining addresses go to a local listener that only returns a refusal.
class RemoteNetwork final : public CefRequestContextHandler {
 public:
  explicit RemoteNetwork(uint16_t port) : blocked(port) {}
  bool ready = false;
  void OnRequestContextInitialized(CefRefPtr<CefRequestContext> context) override {
    ready = true;
    Update(context);
  }
  bool Update(CefRefPtr<CefRequestContext> context) {
    if (!ready) return true;
    NSMutableSet *ports = [NSMutableSet set];
    for (auto *tab : pages)
      if (tab->context == context && tab->ports) [ports unionSet:tab->ports];
    NSString *bypass =
        [@"*;<-loopback>;" stringByAppendingString:[ports.allObjects componentsJoinedByString:@";"]];
    NSString *server = [NSString stringWithFormat:@"127.0.0.1:%u", blocked];
    auto value = CefParseJSON(
        JSON(@{@"mode" : @"fixed_servers", @"server" : server, @"bypass_list" : bypass}).UTF8String,
        JSON_PARSER_RFC);
    CefString reason;
    return value && context->SetPreference("proxy", value, reason);
  }

 private:
  const uint16_t blocked;
  IMPLEMENT_REFCOUNTING(RemoteNetwork);
};

bool Tab::UpdateProxy() {
  if (!remote) return true;
  auto handler = context->GetHandler();
  return handler && static_cast<RemoteNetwork *>(handler.get())->Update(context);
}

Tab *New(NSString *profile, CefRefPtr<CefRequestContext> context) {
  Tab *page = new Tab;
  page->AddRef();
  page->profile = profile;
  page->remote = profile.length > 0;
  page->context = context;
  pages.insert(page);
  return page;
}

void Place(Tab *p, NSView *host, NSRect rect) {
  if (!p->container) {
    if (p->actions) p->clip = [[CellixChromeClip alloc] initWithFrame:rect];
    p->container = p->clip ?: [[NSView alloc] initWithFrame:rect];
  }
  if (p->container.superview != host) {
    [p->container removeFromSuperview];
    [host addSubview:p->container];
  }
  p->container.frame = rect;
  p->container.hidden = NO;
  if (!p->browser && !p->pending && !p->closed) {
    CefWindowInfo info;
    if (p->actions) {
      info.runtime_style = CEF_RUNTIME_STYLE_CHROME;
      info.hidden = true;
      info.bounds = CefRect(0, 0, (int)rect.size.width, (int)rect.size.height + 40);
    } else {
      info.SetAsChild((__bridge void *)p->container,
                      CefRect(0, 0, (int)rect.size.width, (int)rect.size.height));
    }
    p->pending =
        CefBrowserHost::CreateBrowser(info, p, "about:blank", CefBrowserSettings(), nullptr, p->context);
    if (!p->pending)
      p->failure = @"Chromium could not open this tab.";
    else
      ++live;
  }
  if (p->browser) {
    if (p->actions) {
      p->AttachActions();
    } else {
      NSView *child = (__bridge NSView *)p->browser->GetHost()->GetWindowHandle();
      child.frame = p->container.bounds;
    }
  }
}
}  // namespace
// AppKit only delivers the person's own input here. CDP input goes
// directly to the renderer. Cancel queued commands before forwarding the
// native event, and leave the event itself entirely to the page.
extern "C" void cellix_page_user_event(NSEvent *event) {
  switch (event.type) {
    case NSEventTypeLeftMouseDown:
    case NSEventTypeRightMouseDown:
    case NSEventTypeOtherMouseDown:
    case NSEventTypeScrollWheel:
    case NSEventTypeKeyDown:
      break;
    default:
      return;
  }
  for (auto *p : pages) {
    NSView *container = p->actions ? p->clip.chrome : p->container;
    if (!p->driving || !container.window || container.window != event.window ||
        container.isHiddenOrHasHiddenAncestor)
      continue;
    if (event.type == NSEventTypeKeyDown) {
      NSResponder *responder = container.window.firstResponder;
      if (![responder isKindOfClass:NSView.class] || ![(NSView *)responder isDescendantOf:container])
        continue;
    } else if (!NSPointInRect([container convertPoint:event.locationInWindow fromView:nil], container.bounds))
      continue;
    p->human = true;
    p->driving = false;
    p->Cancel();
    p->ClearCursor();
    return;
  }
}

extern "C" int cellix_page_live() { return live + Extensions::Active(); }

extern "C" void *cellix_page_profile(const char *profile, const char *, uint16_t blocked) {
  NSString *key = [NSString stringWithUTF8String:profile];
  if (!key.length) return New(key, CefRequestContext::GetGlobalContext());
  if (![[NSUUID alloc] initWithUUIDString:key]) return nullptr;
  for (auto *other : pages)
    if ([key isEqual:other->profile]) return New(key, other->context);
  // Empty cache_path makes this an off-the-record Chromium context.
  // Never fall back to the local, persistent global context on failure.
  CefRequestContextSettings settings;
  if (!blocked) return nullptr;
  auto context = CefRequestContext::CreateContext(settings, new RemoteNetwork(blocked));
  if (!context || !context->GetCachePath().empty()) return nullptr;
  auto *page = New(key, context);
  page->freshContext = true;
  return page;
}

extern "C" void *cellix_page_popup(Tab *p) {
  if (p->child && p->child->browser) {
    auto *child = p->child;
    p->child = nullptr;
    return child;
  }
  if (!p->popup) return nullptr;
  auto *child = New(p->profile, p->context);
  child->bridge = p->bridge;
  child->ports = p->ports;
  if (p->remote)
    child->redirect = p->popup;
  else
    child->Navigate(p->popup);
  p->popup = nil;
  return child;
}
extern "C" void cellix_page_drop(Tab *p) {
  @autoreleasepool {
    pages.erase(p);
    p->UpdateProxy();
    p->Close();
    p->Release();
  }
}
extern "C" void cellix_page_place(Tab *p, void *parent, double x, double top, double w, double h,
                                  double radius) {
  NSView *host = (__bridge NSView *)parent;
  if (!host || w < 10 || h < 10) return;
  p->seen = frameNumber;
  Place(p, host, NSMakeRect(x, host.isFlipped ? top : host.bounds.size.height - top - h, w, h));
  p->container.wantsLayer = YES;
  CALayer *layer = p->container.layer;
  layer.masksToBounds = YES;
  layer.maskedCorners = kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner;
  layer.cornerRadius = radius;
}
extern "C" void cellix_page_finish() {
  for (Tab *p : pages)
    if (p->seen != frameNumber && !p->container.hidden) {
      p->container.hidden = YES;
      [p->clip hide];
    }
  ++frameNumber;
}

extern "C" Link *cellix_page_channel(Tab *p) {
  if (!p->browser || p->closing || p->human) return nullptr;
  p->Cancel();
  p->channel = std::make_shared<Channel>(p);
  return new Link(p->channel);
}
extern "C" void cellix_channel_drop(Link *link) { delete link; }
extern "C" bool cellix_channel_stopped(Link *link) { return (*link)->stopped; }

// Invoked only by the Rust command worker. A cancelled command may outlive
// the tab but can no longer enqueue input or see the next tab's response.
extern "C" char *cellix_channel_request(Link *link, const char *name, const char *params) {
  @autoreleasepool {
    Link ch = *link;
    if (ch->stopped) return nullptr;
    NSString *method = [NSString stringWithUTF8String:name];
    NSDictionary *args = Object(params, strlen(params));
    if (!args) return nullptr;
    auto reply = std::make_shared<Waiting>();
    dispatch_async(dispatch_get_main_queue(), ^{
      if (ch->stopped) {
        dispatch_semaphore_signal(reply->ready);
        return;
      }
      ch->page->Indicate(method, args);
      if ([method isEqual:@"Cellix.field"]) {
        reply->answer = @"{\"result\":{}}";
        dispatch_semaphore_signal(reply->ready);
        return;
      }
      bool console = [method isEqual:@"Runtime.enable"] || [method isEqual:@"Log.enable"];
      NSString *quiet = [method isEqual:@"Log.enable"] ? @"Log.disable" : @"Runtime.disable";
      if (console) ch->events = [NSMutableArray array];
      ch->page->Request(method, args, ^(NSDictionary *result) {
        if (result && !ch->stopped) {
          reply->answer = JSON(@{@"result" : result, @"events" : ch->events ?: @[]});
          if (console) ch->page->Request(quiet, @{}, nil);
        }
        ch->events = nil;
        dispatch_semaphore_signal(reply->ready);
      });
    });
    for (int i = 0; i < 200 && !ch->stopped; i++) {
      if (!dispatch_semaphore_wait(reply->ready, dispatch_time(DISPATCH_TIME_NOW, 25 * NSEC_PER_MSEC))) {
        return !ch->stopped && reply->answer ? strdup(reply->answer.UTF8String) : nullptr;
      }
    }
    ch->stopped = true;
    return nullptr;
  }
}

// AppKit can autorelease a reference to the browser view when resuming a
// prompt. Drain native temporaries within each call, including in the
// stand-alone harness where there isn't an enclosing NSApplication loop.
// Called on the AppKit thread. A periodic sample never waits for a CDP
// reply. On close, drain the last sample while the context still exists.
extern "C" char *cellix_page_transfer(Tab *p) {
  @autoreleasepool {
    if (!p->remote || !p->transfer) return nullptr;
    auto reply = strdup(JSON(p->transfer).UTF8String);
    p->transfer = nil;
    return reply;
  }
}
// Closing never pumps the application recursively. Start the last read
// after any earlier sample, then let the normal CEF pump deliver it.
extern "C" bool cellix_page_begin_save(Tab *p) {
  @autoreleasepool {
    if (!p->remote || !p->installed || !p->browser || p->closing || p->cleared) return false;
    p->finalRead = true;
    return true;
  }
}

extern "C" char *cellix_page_cookies(Tab *p, bool closing) {
  @autoreleasepool {
    if (!p->remote || p->closing || p->cleared) return nullptr;
    if (p->readingCookies || p->readingStorage) return nullptr;
    if (closing && p->browser && (p->finalRead || !p->savedCookies ||
        (p->storageChanged && p->storageScript && Allowed([NSURL URLWithString:p->url])))) {
      p->savedCookies = nil;
      p->storageChanged = true;
      p->finalRead = false;
      p->ReadCookies();
      return nullptr;
    }
#ifdef CELLIX_VISUAL
    if (closing && p->holdFinal) return nullptr;
#endif
    if (!closing && p->finalRead) return nullptr;
    auto cookies = p->savedCookies;
    auto storage = p->savedStorage;
    if (cookies) {
      p->savedCookies = nil;
      p->savedStorage = nil;
    }
    if (!closing) p->ReadCookies();
    if (!cookies) return nullptr;
    return strdup(JSON(@{@"cookies" : cookies, @"storage" : storage ?: NSNull.null}).UTF8String);
  }
}

extern "C" char *cellix_page_read(Tab *p) {
  @autoreleasepool {
    if (p->actions && p->browser && !p->clip.chrome) p->AttachActions();
    if (p->picking && !p->querying) {
      // The first frame tree or isolated world can still be unavailable.
      // Polling for a person's click cannot finish the scene's automatic
      // selection if its script never ran. Retry that selection instead.
      p->Pick(p->sample ? [choose stringByAppendingString:@"(true)"] : @"globalThis.cellixPicked ?? null");
    }
    NSString *report = p->tools ? JSON(@{@"lines" : p->lines, @"network" : p->network}) : @"";
    NSString *url = p->url ?: @"";
    NSDictionary *state = @{
      @"native_actions" : @(p->actions),
      @"action_left" : p->clip && !NSIsEmptyRect(p->clip.icons) ? @(NSMinX(p->clip.icons)) : NSNull.null,
      @"generation" : @(p->generation),
      @"progress" : @(p->progress),
      @"secure" : @(p->Secure()),
      @"shortcut" : p->shortcut ?: @"",
      @"popup" : @(p->popup != nil || (p->child && p->child->browser)),
      @"closed" : @(p->closed),
      @"cleared" : @(p->cleared),
      @"human" : @(p->human),
      @"found" : p->found ?: NSNull.null,
      @"matches" : @(p->matches),
      @"ordinal" : @(p->ordinal),
      @"download" : p->download ?: @"",
      @"install" : p->storeInstall ?: @"",
      @"diagnostics" : report,
      @"preview" : @(p->preview),
      @"url" : url,
      @"title" : p->title ?: @"",
      @"icon" : p->icon ?: NSNull.null,
      @"back" : @(p->back),
      @"forward" : @(p->forward),
      @"busy" : @(p->loading || p->pending || p->saving || p->next),
      // Not the page that was asked for yet: the blank page a new tab opens on. An agent
      // never takes it for the page it asked for, but it is not loading anything.
      @"first" : @(p->firstDocument),
      @"picking" : @(p->picking),
      @"error" : p->failure ?: @"",
      @"element" : p->element ?: @"",
      @"image" : p->image ?: @"",
      @"source" : p->imageURL ?: @"",
      @"redirect" : p->redirect ?: @"",
      @"resource" : p->resources.firstObject[@"origin"] ?: @""
    };
    p->human = false;
    p->storeInstall = nil;
    p->icon = nil;
    p->shortcut = nil;
    p->failure = nil;
    p->image = nil;
    p->redirect = nil;
    p->element = nil;
    return strdup(JSON(state).UTF8String);
  }
}
extern "C" void cellix_page_act(Tab *p, const char *op, const char *text) {
  @autoreleasepool {
    NSString *arg = [NSString stringWithUTF8String:text];
    Browser b = p->browser;
    if (!strcmp(op, "retire")) {
      p->Retire();
    } else if (!strcmp(op, "storage") && p->remote) {
      p->storageScript = arg;
    } else if (!strcmp(op, "seed") && p->remote) {
      p->storageSeed = arg;
    } else if (!strcmp(op, "download-next") && p->remote) {
      p->ReadDownload();
    } else if (!strcmp(op, "download-finish") && p->remote) {
      p->FinishDownload(arg);
#ifdef CELLIX_VISUAL
    } else if (!strcmp(op, "test-missing-frame")) {
      p->missFirstFrame = true;
    } else if (!strcmp(op, "test-cookies-last") && p->remote) {
      p->cookiesLast = true;
    } else if (!strcmp(op, "test-hold-final") && p->remote) {
      p->holdFinal = *text != 0;
    } else if (!strcmp(op, "test-download") && p->remote) {
      p->autoSaveFixture = true;
#endif
    } else if (!strcmp(op, "action-toolbar") && !p->remote && !p->container && !p->browser) {
      p->actions = true;
    } else if (!strcmp(op, "extensions") && !p->remote) {
      Extensions::Open();
    } else if (!strcmp(op, "driving")) {
      p->driving = arg.length > 0;
      p->motion = [arg isEqual:@"motion"];
      if (!p->driving) p->ClearCursor();
    } else if (!strcmp(op, "restore") && p->freshContext && !p->browser && !p->pending) {
      NSArray *cookies = Object(text, strlen(text))[@"cookies"];
      if ([cookies isKindOfClass:NSArray.class]) p->initialCookies = cookies;
    } else if (!strcmp(op, "ssh"))
      p->bridge = arg;
    else if (!strcmp(op, "ports")) {
      p->ports = [NSSet setWithArray:[arg componentsSeparatedByString:@","]];
      if (!p->UpdateProxy()) {
        p->installed = false;
        p->failure = @"Could not isolate SSH preview ports.";
      }
    } else if (!strcmp(op, "resource"))
      p->Resolve(arg);
    else if (!strcmp(op, "go"))
      p->Navigate(arg);
    else if (!strcmp(op, "tools"))
      p->tools = arg.boolValue;
    else if (!strcmp(op, "cancel-action"))
      p->Cancel();
    else if (!strcmp(op, "stop")) {
      p->Cancel();
      p->Resolve(nil);
      p->firstDocument = false;
      p->next = nil;
      if (b) b->StopLoad();
    } else if (!b)
      return;
    else if (!strcmp(op, "back"))
      b->GoBack();
    else if (!strcmp(op, "forward"))
      b->GoForward();
    else if (!strcmp(op, "history"))
      p->History(arg.intValue < 0 ? -1 : 1);
    else if (!strcmp(op, "hard-reload"))
      b->ReloadIgnoreCache();
    else if (!strcmp(op, "reload"))
      b->Reload();
    else if (!strcmp(op, "find") || !strcmp(op, "next") || !strcmp(op, "previous")) {
      p->found = nil;
      if (!strcmp(op, "find")) p->matches = p->ordinal = 0;
      if (!arg.length)
        b->GetHost()->StopFinding(true);
      else
        b->GetHost()->Find(text, strcmp(op, "previous") != 0, false, strcmp(op, "find") != 0);
    } else if (!strcmp(op, "zoom"))
      b->GetHost()->SetZoomLevel(std::log(std::clamp(arg.doubleValue / 100., 0.5, 2.)) / std::log(1.2));
    else if (!strcmp(op, "dismiss"))
      p->download = nil;
    else if (!strcmp(op, "preview") || !strcmp(op, "capture"))
      p->Snapshot(!strcmp(op, "preview"));
    else if (!strcmp(op, "pick")) {
      p->picking = true;
      p->Pick([choose stringByAppendingString:@"(false)"]);
    } else if (!strcmp(op, "cancel")) {
      p->picking = false;
      p->Pick(@"globalThis.cellixCancel?.();globalThis.cellixPicked=null;true");
    } else if (!strcmp(op, "unfocus")) {
      if (p->clip.owner.keyWindow) [p->container.window makeKeyWindow];
      NSResponder *active = p->container.window.firstResponder;
      if ([active isKindOfClass:NSView.class] && [(NSView *)active isDescendantOf:p->container])
        [p->container.window makeFirstResponder:p->container.superview];
    } else if (!strcmp(op, "clear") && p->container.window) {
      NSAlert *alert = [NSAlert new];
      alert.messageText = @"Clear browser data for this profile?";
      alert.informativeText = p->remote
          ? @"This closes browser tabs on this machine and deletes its saved sign-ins, history, site data and approvals."
          : @"This signs you out of sites in all tabs using this profile.";
      [alert addButtonWithTitle:@"Cancel"];
      [alert addButtonWithTitle:@"Clear data"];
      CefRefPtr<Tab> hold = p;
      [alert beginSheetModalForWindow:p->container.window
                    completionHandler:^(NSModalResponse result) {
                      if (result == NSAlertSecondButtonReturn && !hold->closing) {
                        if (hold->remote) {
                          hold->cleared = true;
                          return;
                        }
                        hold->context->ClearHttpCache(nullptr);
                        hold->context->ClearHttpAuthCredentials(nullptr);
                        hold->context->GetCookieManager(nullptr)->DeleteCookies("", "", nullptr);
                        hold->Request(@"Storage.clearDataForOrigin",
                                      @{@"origin" : @"*", @"storageTypes" : @"all"}, nil);
                      }
                    }];
    }
  }
}

#ifdef CELLIX_VISUAL
// Exercise the late first-open path. An existing window may already
// observe AppKit before Chromium registers its own observers.
@interface CellixAppearanceObserver : NSObject
@end
@implementation CellixAppearanceObserver
- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)object change:(NSDictionary *)change
                      context:(void *)context {}
@end
static CellixAppearanceObserver *appearanceObserver;
static Class observedClass;
extern "C" bool cellix_page_test_observation(bool start) {
  @autoreleasepool {
    if (start) {
      [NSApplication sharedApplication];
      appearanceObserver = [CellixAppearanceObserver new];
      [NSApp addObserver:appearanceObserver forKeyPath:@"appearance" options:0 context:nil];
      observedClass = object_getClass(NSApp);
      return true;
    }
    bool unchanged = object_getClass(NSApp) == observedClass;
    [NSApp removeObserver:appearanceObserver forKeyPath:@"appearance"];
    appearanceObserver = nil;
    return unchanged;
  }
}

// Test-only window with the same child NSView used in a real workspace.
extern "C" void cellix_page_test_reject_cookies(Tab *p) {
  auto frame = p->browser->GetMainFrame();
  if (!frame || !frame->GetURL().ToString().starts_with("https://consent.google.com/")) return;
  frame->ExecuteJavaScript(R"JS(
    Array.from(document.querySelectorAll("button")).find(b => b.innerText.trim() === "Reject all")?.click();
  )JS", frame->GetURL(), 0);
}
// The Store page's own "Add to Chrome", pressed as a person's click is: with a user gesture,
// through any shadow roots. True once the expression has been sent.
extern "C" void cellix_page_test_store_button(Tab *p) {
  p->Request(@"Runtime.evaluate", @{
    @"userGesture" : @YES,
    @"expression" : @R"JS((() => {
      const find = (root) => {
        for (const e of root.querySelectorAll("*")) {
          if ((e.tagName === "BUTTON" || e.getAttribute("role") === "button") &&
              /^\s*Add to Chrome\s*$/.test(e.innerText || e.textContent || "")) return e;
          if (e.shadowRoot) { const f = find(e.shadowRoot); if (f) return f; }
        }
        return null;
      };
      const b = find(document);
      if (b) b.click();
      return !!b;
    })())JS"
  }, ^(NSDictionary *reply) {
    printf("store-button: click found a button: %s\n", [[reply[@"result"][@"value"] description] UTF8String] ?: "no answer");
    fflush(stdout);
  });
}
extern "C" bool cellix_page_test_extension(Tab *p, bool start) {
  if (start) {
    p->storeScript = false;
    p->Request(@"Debugger.enable", @{}, nil);
  }
  return p->storeScript;
}
extern "C" void cellix_page_test_place(Tab *p) {
  @autoreleasepool {
    [NSApp finishLaunching];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 800, p->actions ? 587 : 540)
                                                   styleMask:NSWindowStyleMaskBorderless
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    // CELLIX_FIXTURE_QUIET: behind every other window, never key, taking no pointer, so a
    // check run while the person works neither shows nor takes their typing.
    if (getenv("CELLIX_FIXTURE_QUIET")) {
      window.ignoresMouseEvents = YES;
      [window orderBack:nil];
    } else {
      [window orderFront:nil];
    }
    Place(p, window.contentView, window.contentView.bounds);
    objc_setAssociatedObject(p->container, @selector(contentView), window, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
}
static id<NSAccessibility> MenuButton(id node, NSString *label, int depth) {
  if (!depth || ![node respondsToSelector:@selector(accessibilityRole)]) return nil;
  id<NSAccessibility> item = node;
  if ([item.accessibilityRole isEqual:@"AXWebArea"]) return nil;
  if ([item.accessibilityLabel isEqual:label]) return item;
  for (id child in item.accessibilityChildren) {
    auto found = MenuButton(child, label, depth - 1);
    if (found) return found;
  }
  return nil;
}

static void Press(NSWindow *window, NSPoint point) {
  for (auto type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
    auto event = [NSEvent mouseEventWithType:type location:point modifierFlags:0
               timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber
               context:nil eventNumber:55 clickCount:1 pressure:1.];
    [window sendEvent:event];
  }
}

// Only the explicit, unlocked Store proof captures a window. Request
// one window belonging to this disposable profile, never the whole screen.
static bool CaptureFixtureWindow(NSWindow *window, NSString *name) {
  if (!NSApp.active || !window.visible || window.windowNumber <= 0) return false;
  NSTask *task = [NSTask new];
  task.executableURL = [NSURL fileURLWithPath:@"/usr/sbin/screencapture"];
  NSString *path = [@"target" stringByAppendingPathComponent:name];
  task.arguments = @[@"-x", @"-o", [NSString stringWithFormat:@"-l%ld", window.windowNumber], path];
  if (![task launchAndReturnError:nil]) return false;
  [task waitUntilExit];
  return task.terminationStatus == 0;
}

extern "C" bool cellix_page_test_action(Tab *p, const char *step) {
  @autoreleasepool {
    if (!p->clip.owner) return false;
    auto clip = p->clip;
    [clip place];
    NSRect icons = clip.icons;
    NSWindow *owner = clip.owner;
    if (NSHeight(clip.page) != 540) return false;
    if (!strcmp(step, "activate")) {
      [NSApp activateIgnoringOtherApps:YES];
      [owner makeKeyAndOrderFront:nil];
      return true;
    }
    if (!strcmp(step, "active")) return NSApp.active && owner.keyWindow;
    if (!strcmp(step, "toolbar-picture")) return CaptureFixtureWindow(owner, @"browser-toolbar.png");
    if (!strcmp(step, "popup-picture") || !strcmp(step, "popup") || !strcmp(step, "escape") ||
        !strcmp(step, "dismissed")) {
      for (NSWindow *panel in owner.childWindows) {
        if (!panel.visible || NSWidth(panel.frame) <= 40 || NSHeight(panel.frame) <= 40) continue;
        if (!strcmp(step, "dismissed")) return false;
        if (!strcmp(step, "popup-picture")) return CaptureFixtureWindow(panel, @"browser-popup.png");
        if (!strcmp(step, "escape")) {
          auto e = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:panel.windowNumber
                            context:nil characters:@"\x1b" charactersIgnoringModifiers:@"\x1b" isARepeat:NO keyCode:53];
          [panel sendEvent:e];
          return true;
        }
        // The popup has grown to the document and is anchored at the
        // pinned action, not the extension list.
        NSRect screen = [owner convertRectToScreen:icons];
        CGFloat anchor = NSMinX(screen) + 17;
        return panel.keyWindow && NSMinX(panel.frame) <= anchor && anchor <= NSMaxX(panel.frame)
             && NSWidth(panel.frame) <= 840 && NSHeight(panel.frame) <= 640;
      }
      return !strcmp(step, "dismissed");
    }
    if (!strcmp(step, "outside")) {
      Press(owner, NSMakePoint(20, 20));
      return true;
    }
    if (!strcmp(step, "word-counter")) {
      for (NSWindow *panel in owner.childWindows) {
        if (panel.visible && MenuButton(panel.contentView, @"Unpin Word Counter", 16)) return true;
      }
      return false;
    }
    if (!strcmp(step, "leave")) {
      [clip hide];
      return !owner.visible && !owner.parentWindow;
    }
    if (!strcmp(step, "return")) return owner.visible && owner.parentWindow == clip.window;
    if (NSWidth(icons) < 34) return false;
    if (!strcmp(step, "menu")) {
      Press(owner, NSMakePoint(NSMaxX(icons) - 17, NSMidY(icons)));
      return true;
    }
    if (!strcmp(step, "unpin") || !strcmp(step, "pin")) {
      NSString *name = !strcmp(step, "unpin") ? @"Unpin Cellix fixture" : @"Pin Cellix fixture";
      for (NSWindow *panel in owner.childWindows) {
        if (!panel.isVisible) continue;
        auto button = MenuButton(panel.contentView, name, 16);
        if (!button) continue;
        auto rect = button.accessibilityFrame;
        Press(panel, [panel convertPointFromScreen:NSMakePoint(NSMidX(rect), NSMidY(rect))]);
        return true;
      }
      return false;
    }
    if (!strcmp(step, "unpinned")) return NSWidth(icons) == 34;
    if (NSWidth(icons) != 70) return false;
    if (!strcmp(step, "pinned")) return true;
    if (strcmp(step, "click")) return false;
    Press(owner, NSMakePoint(NSMinX(icons) + 17, NSMidY(icons)));
    return true;
  }
}
extern "C" void cellix_page_test_pump() {
  @autoreleasepool {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
  }
}
extern "C" bool cellix_page_test_feedback(Tab *p) {
  CellixAgentCursor *cursor = p->cursor;
  return cursor && cursor.superview == (p->actions ? p->clip.chrome : p->container) && !cursor.pointer.hidden &&
         cursor.field.frame.size.width > 0 && [cursor hitTest:NSMakePoint(10, 10)] == nil &&
         NSPointInRect(cursor.pointer.position, cursor.field.frame);
}
// CDP omits native UI by design. Composite the current AppKit presentation
// layer over the real page capture in the visual harness only.
extern "C" bool cellix_page_test_overlay(Tab *p, const char *png, const char *output) {
  @autoreleasepool {
    NSData *image = [[NSData alloc] initWithBase64EncodedString:[NSString stringWithUTF8String:png]
                                                        options:0];
    NSBitmapImageRep *bitmap = [NSBitmapImageRep imageRepWithData:image];
    CALayer *layer = p->cursor.layer.presentationLayer;
    if (!layer || !bitmap) return false;
    NSGraphicsContext *graphics = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
    CGContextRef ctx = graphics.CGContext;
    if (!ctx) return false;
    CGContextTranslateCTM(ctx, 0, bitmap.pixelsHigh);
    CGContextScaleCTM(ctx, bitmap.pixelsWide / layer.bounds.size.width,
                      -bitmap.pixelsHigh / layer.bounds.size.height);
    [layer renderInContext:ctx];
    NSData *result = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    return [result writeToFile:[NSString stringWithUTF8String:output] atomically:YES];
  }
}

extern "C" bool cellix_page_test_press(Tab *p) {
  NSView *view = p->actions ? p->clip.chrome : p->container;
  NSWindow *window = view.window;
  NSPoint point = [view convertPoint:NSMakePoint(600, 180) toView:nil];
  for (auto type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
    NSEvent *event = [NSEvent mouseEventWithType:type
                                        location:point
                                   modifierFlags:0
                                       timestamp:NSProcessInfo.processInfo.systemUptime
                                    windowNumber:window.windowNumber
                                         context:nil
                                     eventNumber:1
                                      clickCount:1
                                        pressure:1.0];
    [NSApp sendEvent:event];
  }
  return p->human && !p->cursor && !p->channel;
}

extern "C" double cellix_page_test_zoom(Tab *p) {
  return p->browser ? std::pow(1.2, p->browser->GetHost()->GetZoomLevel()) : 0;
}
#endif

#ifdef CELLIX_VISUAL
extern "C" void cellix_page_sample(Tab *p) {
  p->sample = true;
  NSString *html =
      @"<meta charset=utf-8><title>Orchard · harvest</title>"
       "<link rel=icon href=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 "
       "32'%3E%3Cpath fill='%237cc181' d='M16 10 Q16 0 27 1 Q26 10 16 10'/%3E%3Ccircle cx='16' cy='20' "
       "r='11' fill='%23f47952'/%3E%3C/svg%3E\">"
       "<style>body{font:14px/1.5 system-ui;color:#1d2230;background:#fbfbfd;margin:22px 18px}"
       "header{display:flex;align-items:center;gap:12px}b{font-size:18px}span,p{color:#6a7080}"
       "button{margin-left:auto;background:#1a5ae0;color:white;padding:7px "
       "11px;border:0;border-radius:6px;white-space:nowrap}"
       "table{margin-top:16px;background:white;width:100%;border:1px solid "
       "#e3e6ef;border-radius:9px;border-spacing:0;overflow:hidden}"
       "td,th{padding:7px 12px;text-align:left}th{background:#f2f4f9;font-size:13px}td{border-top:1px solid "
       "#e3e6ef}</style>"
       "<header><b>Orchard</b><span>Harvest · this week</span><button>Export CSV</button></header>"
       "<table><tr><th>Tree</th><th>Picked</th><th>Kg</th></tr><tr><td>Cox 14</td><td>Mon "
       "09:12</td><td>43.5</td></tr>"
       "<tr id='shipment' aria-label='Bramley 3 · NaN'><td>Bramley 3</td><td>Mon 08:40</td><td>NaN</td></tr>"
       "<tr><td>Gala 7</td><td>Sun 17:05</td><td>37</td></tr></table><p>Total 80.5 kg</p>"
       "<script>console.error('Uncaught TypeError: row.kg is undefined');console.info('Read 3 harvest "
       "rows')</script>";
  NSString *base64 = [[html dataUsingEncoding:NSUTF8StringEncoding] base64EncodedStringWithOptions:0];
  p->Navigate([@"data:text/html;base64," stringByAppendingString:base64]);
}
#endif
