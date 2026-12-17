// Chrome owns the toolbar. Keep its actual action views, so extension
// grants, popovers and badges are tied to the same tab as the page.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

@interface CellixChromeClip : NSView
@property(nonatomic, strong) NSView *chrome;
@property(nonatomic, strong) NSWindow *owner;
@property(nonatomic) NSRect icons;
@property(nonatomic) NSRect page;
- (void)attach:(NSView *)view;
- (void)place;
- (void)hide;
- (void)detach;
@end

@implementation CellixChromeClip

// Only examine browser chrome in this process. Do not query a page's
// accessibility tree or require Accessibility permission.
static id<NSAccessibility> Toolbar(id node, int hops) {
  if (!hops || ![node respondsToSelector:@selector(accessibilityRole)]) return nil;
  id<NSAccessibility> item = node;
  NSString *role = item.accessibilityRole;
  if ([role isEqual:NSAccessibilityToolbarRole]) return item;
  if (![role isEqual:NSAccessibilityGroupRole] && hops != 8) return nil;
  for (id child in item.accessibilityChildren) {
    auto toolbar = Toolbar(child, hops - 1);
    if (toolbar) return toolbar;
  }
  return nil;
}

- (NSRect)actions {
  id<NSAccessibility> toolbar = Toolbar(self.chrome, 8);
  for (id<NSAccessibility> group in toolbar.accessibilityChildren) {
    if (![group.accessibilityRole isEqual:NSAccessibilityGroupRole]) continue;
    id<NSAccessibility> last = group.accessibilityChildren.lastObject;
    if (![last.accessibilityRole isEqual:NSAccessibilityPopUpButtonRole] ||
        ![last.accessibilityLabel isEqual:@"Extensions"]) continue;
    NSRect rect = group.accessibilityFrame;
    if (NSIsEmptyRect(rect) || !NSContainsRect(toolbar.accessibilityFrame, rect)) continue;
    return [self convertRect:[self.window convertRectFromScreen:rect] fromView:nil];
  }
  return NSZeroRect;
}

- (void)attach:(NSView *)view {
  if (!view.window || self.chrome) return;
  self.owner = view.window;
  self.chrome = view;
  self.owner.opaque = NO;
  self.owner.backgroundColor = NSColor.clearColor;
  self.owner.movable = NO;
  self.owner.titleVisibility = NSWindowTitleHidden;
  self.owner.titlebarAppearsTransparent = YES;
  self.owner.styleMask = NSWindowStyleMaskBorderless | NSWindowStyleMaskFullSizeContentView;
  self.owner.excludedFromWindowsMenu = YES;
  self.owner.hasShadow = NO;
  self.owner.animationBehavior = NSWindowAnimationBehaviorNone;
  view.wantsLayer = YES;
  view.superview.wantsLayer = YES;
  view.superview.layer.mask = [CAShapeLayer layer];
}

- (void)place {
  if (!self.chrome || !self.window || self.hidden) return;
  if (self.owner.parentWindow != self.window) {
    [self.owner.parentWindow removeChildWindow:self.owner];
    [self.window addChildWindow:self.owner ordered:NSWindowAbove];
  }
  NSRect bounds = self.bounds;
  bounds.size.width = round(bounds.size.width);
  bounds.size.height = round(bounds.size.height);
  // CEF 158's tab strip is 40 pt, followed by its toolbar and separator.
  bounds.size.height += 40;
  NSRect screen = [self.window convertRectToScreen:[self convertRect:bounds toView:nil]];
  if (!NSEqualRects(screen, self.owner.frame))
    [self.owner setFrame:screen display:NO];
  // Match only the page, excluding the full-size compositor and
  // any overlays. On a resize leave the old hit area blank until the
  // WebContents and native window agree on their new bounds.
  NSRect page = NSZeroRect;
  for (NSView *child in self.chrome.subviews) {
    if ([child isKindOfClass:CellixAgentCursor.class]) continue;
    NSRect frame = child.frame;
    if (NSWidth(frame) == NSWidth(bounds) && NSHeight(frame) == NSHeight(bounds) - 87) {
      // AppKit sometimes offsets the first WebContents by the difference
      // between the initial window height and the requested height.
      if (!NSEqualPoints(frame.origin, NSZeroPoint)) [child setFrameOrigin:NSZeroPoint];
      page = child.frame;
      break;
    }
  }
  NSRect icons = [self actions];
  if (NSEqualRects(icons, self.icons) && NSEqualRects(page, self.page)) return;
  self.icons = icons;
  self.page = page;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  CAShapeLayer *mask = (CAShapeLayer *)self.chrome.superview.layer.mask;
  mask.frame = self.chrome.superview.bounds;
  mask.geometryFlipped = self.chrome.superview.isFlipped;
  CGMutablePathRef path = CGPathCreateMutable();
  if (!NSIsEmptyRect(page)) CGPathAddRect(path, nullptr, page);
  if (!NSIsEmptyRect(icons)) {
    CGPathRef pill = CGPathCreateWithRoundedRect(icons, 6, 6, nullptr);
    CGPathAddPath(path, nullptr, pill);
    CGPathRelease(pill);
  }
  mask.path = path;
  CGPathRelease(path);
  [CATransaction commit];
}

- (void)hide {
  [self.owner.parentWindow removeChildWindow:self.owner];
  [self.owner orderOut:nil];
}

- (void)detach {
  [self hide];
  self.chrome = nil;
  self.owner = nil;
}
@end
