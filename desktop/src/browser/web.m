// The view and its callbacks live on AppKit's main thread. The Rust owner
// retains one reference and only reads the results during a Desktop frame.
#import <Cocoa/Cocoa.h>
#import <arpa/inet.h>
#import <WebKit/WebKit.h>

@interface CellixWeb : WKWebView
@property(nonatomic,copy) NSString *shortcut;
@end

@implementation CellixWeb
// AppKit sends key equivalents to the focused WebKit document, outside
// eframe's input loop. Leave page editing, copy/paste and context menus native.
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags mods=event.modifierFlags;
    if ((mods & NSEventModifierFlagCommand) && !(mods & (NSEventModifierFlagControl|NSEventModifierFlagOption))) {
        NSString *key=event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqual:@"r"]) { [self reload]; return YES; }
        NSDictionary *keys=@{@"l":@"location",@"t":@"new",@"w":@"close",@"f":@"find",
                             @"g":@"next",@"=":@"plus",@"+":@"plus",@"-":@"minus",@"0":@"reset"};
        NSString *op=(mods & NSEventModifierFlagShift) && [key isEqual:@"b"] ? @"hide" : keys[key];
        if (op) {self.shortcut=op;return YES;}
    }
    return [super performKeyEquivalent:event];
}
@end

@class CellixPage;
static CellixPage *makePage(WKWebViewConfiguration *config);

@interface CellixPage : NSObject <WKNavigationDelegate,WKUIDelegate,WKDownloadDelegate>
@property(nonatomic,strong) CellixPage *popup;
@property(nonatomic) BOOL closed;
@property(nonatomic,strong) NSNumber *found;
@property(nonatomic) NSUInteger search;
@property(nonatomic,copy) NSString *download;
@property(nonatomic,strong) WKDownload *transfer API_AVAILABLE(macos(11.3));
@property(nonatomic,strong) CellixWeb *web;
@property(nonatomic,copy) NSString *failure;
@property(nonatomic,copy) NSString *redirect;
@property(nonatomic,copy) NSArray<NSString *> *ports;
@property(nonatomic,copy) NSString *element;
@property(nonatomic,copy) NSString *image;
@property(nonatomic,copy) NSString *imageURL;
@property(nonatomic) BOOL picking;
@property(nonatomic) BOOL querying;
@property(nonatomic) BOOL saving;
@property(nonatomic) BOOL preview;
@property(nonatomic) BOOL tools;
@property(nonatomic) BOOL readingTools;
@property(nonatomic) NSTimeInterval lastRead;
@property(nonatomic,copy) NSString *diagnostics;
#ifdef CELLIX_VISUAL
@property(nonatomic) BOOL sample;
#endif
- (void)script:(NSString *)source;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) NSUInteger seen;
@end

// Read a single click. The document has no general-purpose message channel
// into the application. No form values, passwords or document text travel.
static NSString *const choose =
@"(()=>{if(globalThis.cellixCancel)globalThis.cellixCancel();"
"let mark=document.createElement('div');"
"mark.style.cssText='position:fixed;z-index:2147483647;pointer-events:none;outline:2px solid #6c94ff;background:#6c94ff26';"
"document.documentElement.appendChild(mark);"
"let over=e=>{let b=e.target.getBoundingClientRect();Object.assign(mark.style,{left:b.x+'px',top:b.y+'px',width:b.width+'px',height:b.height+'px'})};"
"let done=e=>{e.preventDefault();e.stopImmediatePropagation();"
"let n=e.target,p=[],s=getComputedStyle(n),b=n.getBoundingClientRect();"
"let label=(n.getAttribute('aria-label')||n.innerText||n.localName).slice(0,80).trim().replace(/\\s+/g,' ');"
"while(n&&p.length<7){if(n.id){p.unshift('#'+CSS.escape(n.id));break;}"
"let a=n.parentElement?[...n.parentElement.children].filter(c=>c.localName==n.localName):[];"
"p.unshift(n.localName+(a.length>1?':nth-of-type('+(a.indexOf(n)+1)+')':''));n=n.parentElement;}"
"globalThis.cellixPicked=JSON.stringify({selector:p.join(' > ').slice(0,512),"
"label,x:b.x/innerWidth,y:b.y/innerHeight,w:b.width/innerWidth,h:b.height/innerHeight,"
"box:Math.round(b.width)+' × '+Math.round(b.height),font:s.fontSize+' '+s.fontFamily.slice(0,96),"
"color:s.color,background:s.backgroundColor});globalThis.cellixCancel()};"
"globalThis.cellixPicked=null;"
"globalThis.cellixCancel=()=>{removeEventListener('pointermove',over,true);removeEventListener('click',done,true);mark.remove()};"
"addEventListener('pointermove',over,true);addEventListener('click',done,true);return true})()";

// Keep a bounded, local history from the start of navigation. The page
// gets no native message handler. Desktop reads only when the dock is open.
static NSString *const observe =
@"(()=>{const lines=[];const add=(level,args)=>{try{"
"const text=args.slice(0,12).map(v=>typeof v==='object'?'[object]':String(v).slice(0,512)).join(' ').slice(0,512);"
"lines.push({level,text});if(lines.length>100)lines.shift()}catch{}};"
"for(const level of ['debug','log','info','warn','error']){const fn=console[level];"
"console[level]=function(...args){add(level,args);return fn.apply(this,args)}}"
"addEventListener('error',e=>{if(e.message)add('error',[e.message,e.lineno?'line '+e.lineno:''])});"
"addEventListener('unhandledrejection',e=>add('error',['Unhandled rejection',e.reason?.message||e.reason]));"
"Object.defineProperty(globalThis,'__cellixLog',{value:()=>lines.slice()})})()";

static NSString *const readTools =
@"(()=>{let network=[];for(let r of [...performance.getEntriesByType('navigation'),...performance.getEntriesByType('resource')].slice(-100)){"
"try{let u=new URL(r.name);if(!['http:','https:'].includes(u.protocol))continue;"
"network.push([r.initiatorType,u.pathname.slice(0,240),r.responseStatus||'',Math.round(r.duration)+' ms'].join('  '))}catch{}}"
"return JSON.stringify({lines:globalThis.__cellixLog?.()||[],network})})()";

@implementation CellixPage
- (WKWebView *)webView:(WKWebView *)web createWebViewWithConfiguration:(WKWebViewConfiguration *)config
  forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    if(self.popup || action.targetFrame) return nil;
    // Keep WebKit's supplied configuration so the opener can finish a sign-in.
    self.popup=makePage(config);
    self.popup.ports=self.ports;
    return self.popup.web;
}
- (void)webViewDidClose:(WKWebView *)web { self.closed=YES; }
- (void)find:(NSString *)text backwards:(BOOL)backwards {
    if (@available(macOS 11.0,*)) {
        WKFindConfiguration *options=[WKFindConfiguration new];
        options.wraps=YES;
        options.backwards=backwards;
        options.caseSensitive=NO;
        self.found=nil;
        NSUInteger search=++self.search;
        __weak CellixPage *owner=self;
        [self.web findString:text withConfiguration:options completionHandler:^(WKFindResult *result){
            if (owner.search==search && text.length) owner.found=@(result.matchFound);
        }];
    }
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationResponse:(WKNavigationResponse *)reply
  decisionHandler:(void (^)(WKNavigationResponsePolicy))answer {
    NSString *disposition=nil;
    if ([reply.response isKindOfClass:NSHTTPURLResponse.class]) {
        disposition=[(NSHTTPURLResponse *)reply.response valueForHTTPHeaderField:@"Content-Disposition"];
    }
    if (!reply.canShowMIMEType || [disposition.lowercaseString hasPrefix:@"attachment"]) {
        if (@available(macOS 11.3,*)) {answer(WKNavigationResponsePolicyDownload);return;}
        self.download=@"Downloads require macOS 11.3 or later.";
        answer(WKNavigationResponsePolicyCancel);
        return;
    }
    answer(WKNavigationResponsePolicyAllow);
}
- (void)beginDownload:(WKDownload *)download API_AVAILABLE(macos(11.3)) {
    if (self.transfer) {
        [download cancel:nil];
        self.download=@"Finish the current download first.";
        return;
    }
    self.transfer=download;
    download.delegate=self;
    self.download=@"Starting download…";
}
- (void)webView:(WKWebView *)web navigationAction:(WKNavigationAction *)action didBecomeDownload:(WKDownload *)download API_AVAILABLE(macos(11.3)) {
    [self beginDownload:download];
}
- (void)webView:(WKWebView *)web navigationResponse:(WKNavigationResponse *)response didBecomeDownload:(WKDownload *)download API_AVAILABLE(macos(11.3)) {
    [self beginDownload:download];
}
- (void)download:(WKDownload *)download decideDestinationUsingResponse:(NSURLResponse *)response
  suggestedFilename:(NSString *)filename completionHandler:(void (^)(NSURL *))finish API_AVAILABLE(macos(11.3)) {
    if (!self.web.window || self.web.hidden) {
        self.download=@"Open this tab and retry the download.";
        self.transfer=nil;
        finish(nil);
        return;
    }
    NSSavePanel *panel=NSSavePanel.savePanel;
    panel.nameFieldStringValue=filename.lastPathComponent;
    __weak CellixPage *owner=self;
    [panel beginSheetModalForWindow:self.web.window completionHandler:^(NSModalResponse result){
        CellixPage *page=owner;
        if (result==NSModalResponseOK && page.transfer==download) {
            page.download=[@"Downloading " stringByAppendingString:panel.URL.lastPathComponent];
            finish(panel.URL);
        } else {
            page.transfer=nil;
            page.download=@"Download cancelled";
            finish(nil);
        }
    }];
}
- (void)downloadDidFinish:(WKDownload *)download API_AVAILABLE(macos(11.3)) {
    self.transfer=nil;
    self.download=@"Download complete";
}
- (void)download:(WKDownload *)download didFailWithError:(NSError *)error resumeData:(NSData *)resume API_AVAILABLE(macos(11.3)) {
    self.transfer=nil;
    self.download=error.localizedDescription;
}
- (void)clearData {
    if (!self.web.window) return;
    NSAlert *alert=[NSAlert new];
    alert.messageText=@"Clear browsing data for this profile?";
    alert.informativeText=@"This removes cookies and site storage and signs you out of sites across tabs in this profile.";
    [alert addButtonWithTitle:@"Cancel"];
    [alert addButtonWithTitle:@"Clear Data"];
    WKWebsiteDataStore *store=self.web.configuration.websiteDataStore;
    __weak CellixPage *owner=self;
    [alert beginSheetModalForWindow:self.web.window completionHandler:^(NSModalResponse result) {
        if (result!=NSAlertSecondButtonReturn) return;
        [store removeDataOfTypes:WKWebsiteDataStore.allWebsiteDataTypes modifiedSince:NSDate.distantPast completionHandler:^{
            owner.download=@"Browsing data cleared";
        }];
    }];
}
- (void)readTools {
    if(!self.tools || self.readingTools || self.web.loading)return;
    NSTimeInterval now=NSDate.timeIntervalSinceReferenceDate;
    if(now-self.lastRead<0.35)return;
    self.lastRead=now;
    self.readingTools=YES;
    NSUInteger gen=self.generation;
    __weak CellixPage *owner=self;
    [self.web evaluateJavaScript:readTools completionHandler:^(id reply, NSError *error){
        CellixPage *page=owner;
        page.readingTools=NO;
        if(page && page.generation==gen && !error && [reply isKindOfClass:NSString.class] && [reply length]<150000)
            page.diagnostics=reply;
    }];
}
- (void)webView:(WKWebView *)web didStartProvisionalNavigation:(WKNavigation *)navigation {
    self.generation++;
    self.search++;
    self.found=nil;
    self.diagnostics=nil;
    self.lastRead=0;
    self.failure=nil;
    self.element=nil;
    self.picking=NO;
}
#ifdef CELLIX_VISUAL
// Test the real picker as soon as our offline fixture loads. WebKit
// callbacks must return to the application loop between operations.
- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)navigation {
    if(!self.sample)return;
    self.sample=NO;
    self.picking=YES;
    [self script:[choose stringByAppendingString:@";document.querySelector('#shipment').click();globalThis.cellixPicked"]];
}
#endif
- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    if (error.code!=NSURLErrorCancelled) self.failure=error.localizedDescription;
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    if (error.code!=NSURLErrorCancelled) self.failure=error.localizedDescription;
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)web {
    self.failure=@"Web content stopped. Reload this page to continue.";
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))answer {
    NSURL *url=action.request.URL;
    NSString *scheme=url.scheme.lowercaseString;
    BOOL allow=[scheme isEqual:@"https"] || [scheme isEqual:@"http"] || [url.absoluteString isEqual:@"about:blank"];
    allow=allow&&!url.user.length&&!url.password.length;
    if (allow && self.ports && url.host.length) {
        NSString *host=url.host.lowercaseString;
        struct in_addr ip;
        struct in6_addr ip6;
        NSString *literal=[host stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"[]"]];
        BOOL loopback=[host isEqual:@"localhost"] || [host isEqual:@"localhost."] ||
            (inet_pton(AF_INET, literal.UTF8String, &ip)==1 && (ntohl(ip.s_addr)>>24)==127) ||
            (inet_pton(AF_INET6, literal.UTF8String, &ip6)==1 &&
                (IN6_IS_ADDR_LOOPBACK(&ip6) || (IN6_IS_ADDR_V4MAPPED(&ip6) && ip6.s6_addr[12]==127)));
        BOOL forwarded=[host isEqual:@"127.0.0.1"] && url.port && [self.ports containsObject:url.port.stringValue];
        if(loopback && !forwarded){
            // A link or redirect may point at a second development server.
            // Never send that navigation to a service on this Mac.
            allow=NO;
            if(action.targetFrame.mainFrame && [action.request.HTTPMethod isEqual:@"GET"])
                self.redirect=url.absoluteString;
            else self.failure=@"Open this localhost address in the address bar to forward its port.";
        }
    }
    if (@available(macOS 11.3,*)) {
        if (allow && action.shouldPerformDownload) {answer(WKNavigationActionPolicyDownload);return;}
    }
    answer(allow ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)script:(NSString *)source {
    if (@available(macOS 11.0,*)) {
        NSUInteger gen=self.generation;
        __weak CellixPage *owner=self;
        self.querying=YES;
        [self.web evaluateJavaScript:source inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld completionHandler:^(id value,NSError *error) {
            CellixPage *page=owner;
            page.querying=NO;
            if (!page || gen!=page.generation) return;
            if (error) {
                page.failure=error.localizedDescription;
                page.picking=NO;
            } else if (page.picking && [value isKindOfClass:NSString.class]) {
                page.element=value;
                page.picking=NO;
            }
        }];
    } else {
        self.failure=@"Selecting an element requires macOS 11 or later.";
        self.picking=NO;
    }
}
- (void)snapshot {
    if (self.saving) return;
    self.saving=YES;
    self.imageURL=self.web.URL.absoluteString;
    __weak CellixPage *owner=self;
    NSUInteger gen=self.generation;
    WKSnapshotConfiguration *config=[WKSnapshotConfiguration new];
    config.snapshotWidth=@(MIN(self.web.bounds.size.width,1600));
    [self.web takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image,NSError *error){
        CellixPage *page=owner;
        if(!page)return;
        page.saving=NO;
        if (error || gen!=page.generation) {
            page.failure=error.localizedDescription ?: @"The page changed while taking the screenshot.";
            return;
        }
        NSBitmapImageRep *bitmap=[NSBitmapImageRep imageRepWithData:image.TIFFRepresentation];
        NSData *bytes=[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if (!bytes.length || bytes.length>8*1024*1024) {
            page.failure=@"Could not capture this page in 8 MiB.";
        } else {
            page.image=[bytes base64EncodedStringWithOptions:0];
        }
    }];
}
@end

static NSHashTable<CellixPage *> *pages;
static NSUInteger frame;

static CellixPage *makePage(WKWebViewConfiguration *config) {
    NSCAssert(NSThread.isMainThread,@"WebKit belongs on the main thread");
    CellixPage *page=[CellixPage new];
    page.web=[[CellixWeb alloc] initWithFrame:NSMakeRect(0,0,500,500) configuration:config];
    page.web.navigationDelegate=page;
    page.web.UIDelegate=page;
    if (!pages) pages=[NSHashTable weakObjectsHashTable];
    [pages addObject:page];
    return page;
}

void *cellix_page_profile(const char *profile) {
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
#ifdef CELLIX_VISUAL
    config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
#else
    if (!profile || !*profile) {
        config.websiteDataStore=WKWebsiteDataStore.defaultDataStore;
    } else if (@available(macOS 14.0,*)) {
        NSUUID *uuid=[[NSUUID alloc] initWithUUIDString:[NSString stringWithUTF8String:profile]];
        if (!uuid) return NULL;
        config.websiteDataStore=[WKWebsiteDataStore dataStoreForIdentifier:uuid];
    } else {
        config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
    }
#endif
    [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:observe
        injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES]];
    return (__bridge_retained void *)makePage(config);
}

void *cellix_page_popup(void *ptr) {
    CellixPage *page=(__bridge CellixPage *)ptr;
    CellixPage *child=page.popup;
    page.popup=nil;
    return (__bridge_retained void *)child;
}

void cellix_page_drop(void *ptr) {
    CellixPage *page=(__bridge_transfer CellixPage *)ptr;
    [page.web stopLoading];
    [page.web removeFromSuperview];
    page.web.navigationDelegate=nil;
    page.web.UIDelegate=nil;
    if (@available(macOS 11.3,*)) [page.transfer cancel:nil];
}

void cellix_page_place(void *ptr,void *parent,double left,double top,double width,double height) {
    CellixPage *page=(__bridge CellixPage *)ptr;
    NSView *host=(__bridge NSView *)parent;
    if (!host || width<10 || height<10)return;
    page.seen=frame;
    if(page.web.superview!=host){
        [page.web removeFromSuperview];
        [host addSubview:page.web];
    }
    CGFloat y=host.isFlipped?top:host.bounds.size.height-top-height;
    page.web.frame=NSMakeRect(left,y,width,height);
    page.web.hidden=NO;
}

// The window may switch workspaces, split, or show a dialog. An overlay
// which wasn't placed in the new frame mustn't cover the new content.
void cellix_page_finish(void) {
    for(CellixPage *page in pages) if(page.seen!=frame)page.web.hidden=YES;
    frame++;
}

void cellix_page_act(void *ptr,const char *op,const char *text){
    CellixPage *page=(__bridge CellixPage *)ptr;
    NSString *arg=[NSString stringWithUTF8String:text];
    WKWebView *web=page.web;
    if(!strcmp(op,"ports"))page.ports=[arg componentsSeparatedByString:@","];
    else if(!strcmp(op,"clear"))[page clearData];
    else if(!strcmp(op,"dismiss"))page.download=nil;
    else if(!strcmp(op,"zoom")){
        if (@available(macOS 11.0,*)) web.pageZoom=MAX(0.5,MIN(2.0,arg.doubleValue/100.));
    }
    else if(!strcmp(op,"find")||!strcmp(op,"next")||!strcmp(op,"previous"))
        [page find:arg backwards:!strcmp(op,"previous")];
    else if(!strcmp(op,"go")){
        NSURL *url=[NSURL URLWithString:arg];
        if(url)[web loadRequest:[NSURLRequest requestWithURL:url]];
        else page.failure=@"Check the page address.";
    }else if(!strcmp(op,"back"))[web goBack];
    else if(!strcmp(op,"forward"))[web goForward];
    else if(!strcmp(op,"reload"))[web reload];
    else if(!strcmp(op,"stop"))[web stopLoading];
    else if(!strcmp(op,"pick")){
        page.picking=YES;
        [page script:choose];
    }else if(!strcmp(op,"cancel")){
        page.picking=NO;
        [page script:@"globalThis.cellixCancel?.();globalThis.cellixPicked=null;true"];
    }else if(!strcmp(op,"tools")){
        page.tools=arg.boolValue;
        page.lastRead=0;
        if(@available(macOS 13.3,*))web.inspectable=page.tools;
    }else if(!strcmp(op,"capture") || !strcmp(op,"preview")){
        if(!page.saving){
            page.preview=!strcmp(op,"preview");
            [page snapshot];
        }
    }
    else if(!strcmp(op,"unfocus")){
        NSResponder *active=web.window.firstResponder;
        if ([active isKindOfClass:NSView.class] && [(NSView *)active isDescendantOf:web])
            [web.window makeFirstResponder:web.superview];
    }

}

char *cellix_page_read(void *ptr){
    CellixPage *page=(__bridge CellixPage *)ptr;
    if(page.picking&&!page.querying)[page script:@"globalThis.cellixPicked ?? null"];
    WKWebView *web=page.web;
    [page readTools];
    NSDictionary *state=@{@"progress":@(web.estimatedProgress),@"secure":(web.hasOnlySecureContent && web.serverTrust!=NULL ? @YES : @NO),
        @"shortcut":page.web.shortcut?:@"",@"popup":(page.popup ? @YES : @NO),@"closed":@(page.closed),
        @"found":page.found?:NSNull.null,@"download":page.download?:@"",
        @"diagnostics":page.diagnostics?:@"",@"preview":@(page.preview),@"url":web.URL.absoluteString?:@"",@"title":web.title?:@"",
        @"back":@(web.canGoBack),@"forward":@(web.canGoForward),@"busy":(web.loading || page.saving ? @YES : @NO),
        @"picking":@(page.picking),@"error":page.failure?:@"",@"element":page.element?:@"",
        @"image":page.image?:@"",@"source":page.imageURL?:@"",@"redirect":page.redirect?:@""};
    page.web.shortcut=nil;
    page.redirect=nil;
    page.image=nil;
    page.failure=nil;
    page.element=nil;
    NSData *data=[NSJSONSerialization dataWithJSONObject:state options:0 error:nil];
    return strdup([[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] UTF8String]?:"{}");
}

#ifdef CELLIX_VISUAL
void cellix_page_sample(void *ptr) {
    CellixPage *page=(__bridge CellixPage *)ptr;
    page.sample=YES;
    [page.web loadHTMLString:@"<title>Orchard · harvest</title>"
    "<style>body{font:14px/1.5 system-ui;color:#1d2230;background:#fbfbfd;margin:22px 18px}"
    "header{display:flex;align-items:center;gap:12px}b{font-size:18px}span,p{color:#6a7080}"
    "button{margin-left:auto;background:#1a5ae0;color:white;padding:7px 11px;border:0;border-radius:6px;white-space:nowrap}"
    "table{margin-top:16px;background:white;width:100%;border:1px solid #e3e6ef;border-radius:9px;border-spacing:0;overflow:hidden}"
    "td,th{padding:7px 12px;text-align:left}th{background:#f2f4f9;font-size:13px}td{border-top:1px solid #e3e6ef}</style>"
    "<header><b>Orchard</b><span>Harvest · this week</span><button>Export CSV</button></header>"
    "<table><tr><th>Tree</th><th>Picked</th><th>Kg</th></tr><tr><td>Cox 14</td><td>Mon 09:12</td><td>43.5</td></tr>"
    "<tr id='shipment' aria-label='Bramley 3 · NaN'><td>Bramley 3</td><td>Mon 08:40</td><td>NaN</td></tr>"
    "<tr><td>Gala 7</td><td>Sun 17:05</td><td>37</td></tr></table><p>Total 80.5 kg</p>"
    "<script>console.error('Uncaught TypeError: row.kg is undefined');console.info('Read 3 harvest rows')</script>"
                   baseURL:[NSURL URLWithString:@"https://orchard.example/harvest"]];
}
#endif
