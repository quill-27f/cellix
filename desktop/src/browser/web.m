// The view and its callbacks live on AppKit's main thread. The Rust owner
// retains one reference and only reads the results during a Desktop frame.
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

@interface CellixPage : NSObject <WKNavigationDelegate>
@property(nonatomic,strong) WKWebView *web;
@property(nonatomic,copy) NSString *failure;
@property(nonatomic,copy) NSString *element;
@property(nonatomic,copy) NSString *image;
@property(nonatomic,copy) NSString *imageURL;
@property(nonatomic) BOOL picking;
@property(nonatomic) BOOL querying;
@property(nonatomic) BOOL saving;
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
"while(n&&p.length<7){if(n.id){p.unshift('#'+CSS.escape(n.id));break;}"
"let a=n.parentElement?[...n.parentElement.children].filter(c=>c.localName==n.localName):[];"
"p.unshift(n.localName+(a.length>1?':nth-of-type('+(a.indexOf(n)+1)+')':''));n=n.parentElement;}"
"globalThis.cellixPicked=JSON.stringify({selector:p.join(' > ').slice(0,512),"
"box:Math.round(b.width)+' × '+Math.round(b.height),font:s.fontSize+' '+s.fontFamily.slice(0,96),"
"color:s.color,background:s.backgroundColor});globalThis.cellixCancel()};"
"globalThis.cellixPicked=null;"
"globalThis.cellixCancel=()=>{removeEventListener('pointermove',over,true);removeEventListener('click',done,true);mark.remove()};"
"addEventListener('pointermove',over,true);addEventListener('click',done,true);return true})()";

@implementation CellixPage
- (void)webView:(WKWebView *)web didStartProvisionalNavigation:(WKNavigation *)navigation {
    self.generation++;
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

void *cellix_page_new(void) {
    NSCAssert(NSThread.isMainThread,@"WebKit belongs on the main thread");
    CellixPage *page=[CellixPage new];
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
    page.web=[[WKWebView alloc] initWithFrame:NSMakeRect(0,0,500,500) configuration:config];
    page.web.navigationDelegate=page;
    if (!pages) pages=[NSHashTable weakObjectsHashTable];
    [pages addObject:page];
    return (__bridge_retained void *)page;
}

void cellix_page_drop(void *ptr) {
    CellixPage *page=(__bridge_transfer CellixPage *)ptr;
    [page.web stopLoading];
    [page.web removeFromSuperview];
    page.web.navigationDelegate=nil;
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
    if(!strcmp(op,"go")){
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
        if(@available(macOS 13.3,*))web.inspectable=arg.boolValue;
    }else if(!strcmp(op,"capture"))[page snapshot];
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
    NSDictionary *state=@{@"url":web.URL.absoluteString?:@"",@"title":web.title?:@"",
        @"back":@(web.canGoBack),@"forward":@(web.canGoForward),@"busy":(web.loading || page.saving ? @YES : @NO),
        @"picking":@(page.picking),@"error":page.failure?:@"",@"element":page.element?:@"",
        @"image":page.image?:@"",@"source":page.imageURL?:@""};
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
    [page.web loadHTMLString:@"<title>Orchard</title><style>body{font:18px system-ui;padding:48px;color:#213e34;background:#f8f6ee}h1{font-size:36px}button{background:#215d47;color:white;padding:12px 20px;font:inherit;border:0;border-radius:8px}</style><h1>Orchard harvest</h1><p>Gather 27 baskets by noon.</p><button id='shipment'>Review shipment</button>"
                   baseURL:[NSURL URLWithString:@"https://orchard.example/harvest"]];
}
#endif
