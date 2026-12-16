// An AppKit overlay belongs to the tab, never the web document. It cannot
// intercept the person's input or enter a screenshot used for coordinates.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

@interface CellixAgentCursor : NSView
@property(nonatomic) BOOL motion;
@property(nonatomic, readonly) CAShapeLayer *pointer;
@property(nonatomic, readonly) CALayer *ring;
@property(nonatomic, readonly) CALayer *field;
- (void)moveTo:(NSPoint)point click:(BOOL)pressed;
- (void)highlight:(NSRect)box;
@end

@implementation CellixAgentCursor
- (BOOL)isFlipped {
  return YES;
}
- (NSView *)hitTest:(NSPoint)point {
  return nil;
}

- (instancetype)initWithFrame:(NSRect)frame {
  if ((self = [super initWithFrame:frame])) {
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    self.wantsLayer = YES;
    self.layer.masksToBounds = YES;
    NSColor *ink = [NSColor colorWithSRGBRed:0.68 green:0.34 blue:0.94 alpha:1];
    _motion = YES;
    _field = [CALayer layer];
    _field.cornerRadius = 5;
    _field.borderColor = ink.CGColor;
    _field.borderWidth = 2;
    _field.backgroundColor = [ink colorWithAlphaComponent:.09].CGColor;
    _field.opacity = 0;
    [self.layer addSublayer:_field];
    _ring = [CALayer layer];
    _ring.bounds = CGRectMake(0, 0, 36, 36);
    _ring.cornerRadius = 18;
    _ring.borderWidth = 2;
    _ring.borderColor = ink.CGColor;
    _ring.backgroundColor = [ink colorWithAlphaComponent:.18].CGColor;
    _ring.opacity = 0;
    [self.layer addSublayer:_ring];
    _pointer = [CAShapeLayer layer];
    _pointer.bounds = CGRectMake(0, 0, 20, 23);
    _pointer.anchorPoint = CGPointZero;
    CGMutablePathRef path = CGPathCreateMutable();
    CGPoint points[] = {{0, 0}, {17, 11}, {9, 12}, {5, 20}};
    CGPathAddLines(path, nullptr, points, 4);
    CGPathCloseSubpath(path);
    _pointer.path = path;
    CGPathRelease(path);
    _pointer.fillColor = ink.CGColor;
    _pointer.lineJoin = kCALineJoinRound;
    _pointer.strokeColor = NSColor.whiteColor.CGColor;
    _pointer.lineWidth = 1.6;
    _pointer.shadowOpacity = .28;
    _pointer.shadowOffset = CGSizeMake(0, 1.5);
    _pointer.shadowRadius = 2;
    _pointer.hidden = YES;
    [self.layer addSublayer:_pointer];
  }
  return self;
}

// The model layer stays at its final position. A quick sequence of moves
// continues from the position currently visible on screen.
- (void)moveTo:(NSPoint)point click:(BOOL)pressed {
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  if (!CGPointEqualToPoint(point, _pointer.position)) {
    if (self.motion && !_pointer.hidden) {
      CABasicAnimation *move = [CABasicAnimation animationWithKeyPath:@"position"];
      move.fromValue = [NSValue valueWithPoint:(_pointer.presentationLayer ?: _pointer).position];
      move.toValue = [NSValue valueWithPoint:point];
      move.duration = .085;
      [_pointer addAnimation:move forKey:@"move"];
    }
    _pointer.position = point;
  }
  _pointer.hidden = NO;
  if (pressed) {
    _ring.position = point;
    if (self.motion) {
      CABasicAnimation *grow = [CABasicAnimation animationWithKeyPath:@"transform.scale"];
      grow.fromValue = @0.25;
      grow.toValue = @1;
      grow.duration = .38;
      [_ring addAnimation:grow forKey:@"press"];
    }
    [self showBriefly:_ring seconds:.42];
  }
  [CATransaction commit];
}
- (void)showBriefly:(CALayer *)layer seconds:(double)duration {
  CAKeyframeAnimation *flash = [CAKeyframeAnimation animationWithKeyPath:@"opacity"];
  flash.values = @[ @1, @1, @0 ];
  flash.keyTimes = @[ @0, self.motion ? @0.45 : @0.999, @1 ];
  flash.duration = duration;
  [layer addAnimation:flash forKey:@"flash"];
}
- (void)highlight:(NSRect)box {
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  _field.frame = CGRectInset(box, -2, -2);
  [self showBriefly:_field seconds:.85];
  [CATransaction commit];
}
@end
