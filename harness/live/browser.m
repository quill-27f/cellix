// Real WebKit and the Desktop bridge, outside eframe's screenshot build.
// The runner gives each test a new named store, its own server and a deadline.
#import "../../desktop/src/browser/web.m"

static NSDictionary *readState(void *page) {
    char *bytes=cellix_page_read(page);
    NSData *data=[NSData dataWithBytesNoCopy:bytes length:strlen(bytes) freeWhenDone:YES];
    return [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
}

static void waitFor(NSString *what, BOOL (^ready)(void)) {
    NSDate *end=[NSDate dateWithTimeIntervalSinceNow:8];
    while (!ready()) {
        if(end.timeIntervalSinceNow<=0) {
            NSLog(@"Timed out waiting for %@",what);
            exit(1);
        }
        @autoreleasepool {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
        }
    }
}

static NSDictionary *action(void *page, NSDictionary *operation,NSString *expected) {
    static NSUInteger serial=0;
    serial++;
    NSString *source=[NSString stringWithContentsOfFile:@"crates/cellix-wire/src/page.js"
        encoding:NSUTF8StringEncoding error:nil];
    if(!source.length) exit(1);
    NSData *request=[NSJSONSerialization dataWithJSONObject:@{@"id":@(serial),@"operation":operation,@"expected":expected}
        options:0 error:nil];
    NSString *json=[[NSString alloc] initWithData:request encoding:NSUTF8StringEncoding];
    cellix_page_command(page,source.UTF8String,json.UTF8String);
    __block NSDictionary *response=nil;
    waitFor(operation[@"op"],^BOOL{
        NSDictionary *state=readState(page);
        if([state[@"image"] length]) { NSLog(@"Agent capture escaped into evidence");exit(1); }
        if(![state[@"answer"] isKindOfClass:NSDictionary.class]) return NO;
        response=state[@"answer"];
        return [response[@"id"] unsignedIntegerValue]==serial;
    });
    return response;
}

static void checkActions(void *page, NSString *url){
    cellix_page_act(page,"tools","0");
    NSString *(^run)(NSDictionary *)=^NSString *(NSDictionary *op){
        NSDictionary *reply=action(page,op,url);
        if(!reply[@"output"]){NSLog(@"%@ failed: %@",op,reply);exit(1);}
        return reply[@"output"];
    };
    NSString *tree=run(@{@"op":@"tree"});
    if(![tree containsString:@"heading \"Bramley\""] ||
       ![tree containsString:@"textbox \"Weight\" #kg"] ||
       ![tree containsString:@"button \"Apply\" #apply"] || [tree containsString:@"unreadable"]) {
        NSLog(@"Bad tree: %@",tree);exit(1);
    }
    if(![run(@{@"op":@"find",@"text":@"weight"}) containsString:@"#kg"])exit(1);
    if([run(@{@"op":@"read"}) containsString:@"unreadable"])exit(1);
    if(!action(page,@{@"op":@"read"},@"https://changed.example/")[@"error"])exit(1);
    if(!action(page,@{@"op":@"type",@"selector":@"#secret",@"text":@"x"},url)[@"error"])exit(1);
    if(!action(page,@{@"op":@"click",@"selector":@"#logout"},url)[@"error"])exit(1);
    if(!action(page,@{@"op":@"screenshot"},url)[@"error"])exit(1);
    run(@{@"op":@"fill",@"selector":@"#kg",@"text":@"3"});
    run(@{@"op":@"type",@"selector":@"#kg",@"text":@"2"});
    run(@{@"op":@"click",@"selector":@"#apply"});
    if(![run(@{@"op":@"read"}) containsString:@"Packed 32 kg"])exit(1);
    if(![run(@{@"op":@"scroll",@"pixels":@150}) isEqual:@"Scrolled to 150"])exit(1);
    if(![run(@{@"op":@"screenshot"}) hasPrefix:@"iVBOR"])exit(1);
    if(![run(@{@"op":@"console"}) containsString:@"harvest"])exit(1);
    NSString *network=run(@{@"op":@"network"});
    if(![network containsString:@"/fruit"] || [network containsString:@"private-query"]) exit(1);
    puts("Agent reads, roles, find, fill, type, click, scroll, screenshot, diagnostics and refusal passed");
}

int main(int argc, char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        if (argc!=4 && argc!=6) return 2;
        NSUUID *profile=[[NSUUID alloc] initWithUUIDString:[NSString stringWithUTF8String:argv[1]]];
        if (!profile) return 2;
        if(!strcmp(argv[3],"remove")) {
            // Initialise WebKit before asking its storage process to drop a profile.
            WKWebViewConfiguration *config=[WKWebViewConfiguration new];
            config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
            __attribute__((objc_precise_lifetime)) WKWebView *view=[[WKWebView alloc] initWithFrame:NSZeroRect configuration:config];
            __block BOOL done=NO;
            [WKWebsiteDataStore removeDataStoreForIdentifier:profile completionHandler:^(NSError *error){
                if(error){NSLog(@"%@",error);exit(1);}
                done=YES;
            }];
            waitFor(@"removing the test profile",^BOOL{return done;});
            return 0;
        }
        void *ptr=cellix_page_profile(argv[1]);
        CellixPage *owner=(__bridge CellixPage *)ptr;
        if(!strcmp(argv[3],"ports") && argc==6) {
            NSString *bridge=[NSString stringWithContentsOfFile:@"desktop/src/browser/forward.js"
                encoding:NSUTF8StringEncoding error:nil];
            if(!bridge.length) return 1;
            cellix_page_act(ptr,"ssh",bridge.UTF8String);
            NSString *listener=[NSURL URLWithString:[NSString stringWithUTF8String:argv[2]]].port.stringValue;
            NSString *first=[@"127.0.0.1:" stringByAppendingString:listener];
            NSString *second=[NSString stringWithUTF8String:argv[5]];
            NSString *ports=[NSString stringWithFormat:@"%@,127.0.0.1:%@",first,[NSURL URLWithString:second].port];
            cellix_page_act(ptr,"ports",ports.UTF8String);
            cellix_page_act(ptr,"go",argv[2]);
            waitFor(@"a request for a second preview port",^BOOL{
                NSDictionary *state=readState(ptr);
                if([state[@"error"] length]) {NSLog(@"%@",state[@"error"]);exit(1);}
                return [state[@"resource"] isEqual:[NSString stringWithUTF8String:argv[4]]];
            });
            cellix_page_act(ptr,"resource",second.UTF8String);
            waitFor(@"the API on the forwarded port",^BOOL{
                return [readState(ptr)[@"title"] isEqual:@"Forwarded"];
            });
            cellix_page_drop(ptr);
            return 0;
        }
        cellix_page_act(ptr,"tools","1");
        cellix_page_act(ptr,"go",argv[2]);
        NSString *expected=[NSString stringWithUTF8String:argv[3]];
        waitFor(expected,^BOOL{
            NSDictionary *state=readState(ptr);
            return [state[@"title"] isEqual:expected] && [state[@"diagnostics"] containsString:@"harvest"];
        });
        cellix_page_act(ptr,"find","Bramley");
        waitFor(@"find in page",^BOOL{return [readState(ptr)[@"found"] isEqual:@YES];});
        cellix_page_act(ptr,"find","missing text");
        waitFor(@"missing text",^BOOL{return [readState(ptr)[@"found"] isEqual:@NO];});
        cellix_page_act(ptr,"zoom","140");
        if (fabs(owner.web.pageZoom-1.4)>0.001) return 1;
        cellix_page_act(ptr,"capture","");
        waitFor(@"screenshot",^BOOL{return [readState(ptr)[@"image"] hasPrefix:@"iVBOR"];});
        __block BOOL saved=NO;
        [owner.web.configuration.websiteDataStore.httpCookieStore getAllCookies:^(NSArray<NSHTTPCookie *> *cookies){
            for(NSHTTPCookie *cookie in cookies) if ([cookie.name isEqual:@"test_orchard"]) saved=YES;
        }];
        waitFor(@"the test cookie",^BOOL{return saved;});
        cellix_page_act(ptr,"zoom","100");
        checkActions(ptr,[NSString stringWithUTF8String:argv[2]]);
        // A popup created by the page gets a separate tab with its opener
        // and the same store. Only this fixture can open one without a click.
        owner.web.configuration.preferences.javaScriptCanOpenWindowsAutomatically=YES;
        [owner.web evaluateJavaScript:@"window.open('/popup');true" completionHandler:nil];
        waitFor(@"popup tab",^BOOL{return [readState(ptr)[@"popup"] boolValue];});
        void *child=cellix_page_popup(ptr);
        if (!child || cellix_page_popup(ptr)) return 1;
        waitFor(@"popup shares the signed-in profile",^BOOL{
            NSDictionary *state=readState(child);
            return [state[@"title"] isEqual:@"Returning"] && [state[@"url"] hasSuffix:@"/popup"];
        });
        CellixPage *popup=(__bridge CellixPage *)child;
        [popup.web evaluateJavaScript:@"if(window.opener) window.close()" completionHandler:nil];
        waitFor(@"closing the popup",^BOOL{return [readState(child)[@"closed"] boolValue];});
        cellix_page_drop(child);
        if (![readState(ptr)[@"title"] isEqual:expected]) return 1;
        cellix_page_drop(ptr);
        printf("%s, find, zoom, screenshot and popup passed\n",argv[3]);
        return 0;
    }
}
