#import "SummitObjC.h"
NSException * _Nullable SummitTryObjC(NS_NOESCAPE void (^block)(void)) {
    @try { block(); return nil; }
    @catch (NSException *e) { return e; }
}
#import <objc/objc-exception.h>
static objc_exception_preprocessor previous;
static id summitPreprocess(id e) {
    if ([e isKindOfClass:[NSException class]]) {
        NSException *x = e;
        NSArray *frames = [NSThread callStackSymbols];
        NSRange r = NSMakeRange(0, MIN((NSUInteger)14, frames.count));
        fprintf(stderr, "objc exception: %s: %s\n%s\n", x.name.UTF8String, (x.reason ?: @"").UTF8String,
                [[frames subarrayWithRange:r] componentsJoinedByString:@"\n"].UTF8String);
    }
    return previous ? previous(e) : e;
}
void SummitLogObjCExceptions(void) { previous = objc_setExceptionPreprocessor(summitPreprocess); }

// MARK: - [uifix] layout tracer
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <QuartzCore/QuartzCore.h>
static NSMutableDictionary<NSString *, NSNumber *> *traceCounts;
static NSMutableDictionary<NSString *, NSArray<NSNumber *> *> *traceStacks;
static void traceBump(NSString *kind, id view) {
    if (![NSThread isMainThread]) return;
    NSString *k = [NSString stringWithFormat:@"%@:%@", kind, NSStringFromClass([view class])];
    traceCounts[k] = @(traceCounts[k].integerValue + 1);
    // [akshell] Raw return addresses only (microseconds); symbolicated when a report asks for them. Symbolicating
    // here (20–150 ms of dladdr per new view class) showed up as hangs in the timing suites (top-bar search focus).
    if (!traceStacks[k]) {
        NSArray<NSNumber *> *s = [NSThread callStackReturnAddresses];
        traceStacks[k] = [s subarrayWithRange:NSMakeRange(0, MIN((NSUInteger)28, s.count))];
    }
}
static void (*origNeedsLayout)(id, SEL, BOOL);
static void (*origIntrinsic)(id, SEL);
static void tracedNeedsLayout(id self, SEL _cmd, BOOL v) { if (v) traceBump(@"needsLayout", self); origNeedsLayout(self, _cmd, v); }
static void tracedIntrinsic(id self, SEL _cmd) { traceBump(@"intrinsic", self); origIntrinsic(self, _cmd); }
void SummitLayoutTraceInstall(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        traceCounts = [NSMutableDictionary new];
        traceStacks = [NSMutableDictionary new];
        Method m1 = class_getInstanceMethod([NSView class], @selector(setNeedsLayout:));
        origNeedsLayout = (void (*)(id, SEL, BOOL))method_setImplementation(m1, (IMP)tracedNeedsLayout);
        Method m2 = class_getInstanceMethod([NSView class], @selector(invalidateIntrinsicContentSize));
        origIntrinsic = (void (*)(id, SEL))method_setImplementation(m2, (IMP)tracedIntrinsic);
    });
}
NSDictionary<NSString *, NSNumber *> *SummitLayoutTraceCounts(void) { return traceCounts ? [traceCounts copy] : @{}; }
#include <execinfo.h>
NSDictionary<NSString *, NSString *> *SummitLayoutTraceStacks(void) {
    NSMutableDictionary<NSString *, NSString *> *out = [NSMutableDictionary new];
    [traceStacks enumerateKeysAndObjectsUsingBlock:^(NSString *k, NSArray<NSNumber *> *a, BOOL *stop) {
        void *frames[28]; int n = (int)MIN(a.count, (NSUInteger)28);
        for (int i = 0; i < n; i++) frames[i] = (void *)a[i].unsignedLongValue;
        char **sym = backtrace_symbols(frames, n);
        NSMutableArray *lines = [NSMutableArray new];
        for (int i = 0; i < n; i++) [lines addObject:@(sym[i])];
        free(sym);
        out[k] = [lines componentsJoinedByString:@"\n"];
    }];
    return out;
}
void SummitLayoutTraceReset(void) { [traceCounts removeAllObjects]; [traceStacks removeAllObjects]; }

// MARK: - [int] silent UI QA
static NSInteger silencedCount = 0;
static NSMutableDictionary<NSString *, NSString *> *silencedSites;
static BOOL summitSilentPlay(id self, SEL _cmd) {
    silencedCount += 1;
    NSArray<NSString *> *frames = [NSThread callStackSymbols];
    NSString *site = frames.count > 2 ? frames[2] : @"?";
    fprintf(stderr, "uiqa: sound silenced (NSSound play %s) at %s\n", ([(NSSound *)self name] ?: @"unnamed").UTF8String, site.UTF8String);
    if (!silencedSites[site] && silencedSites.count < 50) {
        NSRange r = NSMakeRange(1, MIN((NSUInteger)10, frames.count - 1));
        silencedSites[site] = [NSString stringWithFormat:@"NSSound play (%@)\n%@", [(NSSound *)self name] ?: @"unnamed",
                               [[frames subarrayWithRange:r] componentsJoinedByString:@"\n"]];
    }
    return NO;
}
void SummitSilenceSounds(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        silencedSites = [NSMutableDictionary dictionary];
        Method m = class_getInstanceMethod([NSSound class], @selector(play));
        if (m) method_setImplementation(m, (IMP)summitSilentPlay);
    });
}
NSInteger SummitSilencedSoundCount(void) { return silencedCount; }
NSArray<NSString *> *SummitSilencedSoundSites(void) { return silencedSites.allValues ?: @[]; }

// MARK: [r31] the display walk skips kept, hidden screens

BOOL SummitVeilWalkAll = NO;
long SummitVeilSkipped = 0, SummitVeilWalked = 0;
#define VEIL_MAX 64
static struct { __weak NSView *view; const void *ptr; double last; int areas; } veil[VEIL_MAX];   // areas: 1 = tracking areas not kept up, 2 = cursor rects neither
static int veilCount = 0;
static double veilAny = 0;
static void (*tickle)(NSView *, SEL) = NULL;

static double actingUntil = 0;
void SummitVeilActing(double seconds) { actingUntil = MAX(actingUntil, NSProcessInfo.processInfo.systemUptime + seconds); }

static BOOL userActing(double now) {
    if (now < actingUntil) return YES;
    NSEvent *e = NSApp.currentEvent;
    if (!e) return NO;
    switch (e.type) {
        case NSEventTypeKeyDown: case NSEventTypeKeyUp: case NSEventTypeLeftMouseDown: case NSEventTypeLeftMouseUp:
        case NSEventTypeLeftMouseDragged: case NSEventTypeRightMouseDown: case NSEventTypeScrollWheel: case NSEventTypeMagnify:
            return now - e.timestamp < 0.35;
        default: return NO;
    }
}

static void veilTickle(NSView *self, SEL cmd) {
    if (veilCount > 0 && NSThread.isMainThread) {
        const void *p = (__bridge const void *)self;
        for (int i = 0; i < veilCount; i++) {
            if (veil[i].ptr != p) continue;
            if (veil[i].view != self) break;   // a freed view's address, used again
            double now = NSProcessInfo.processInfo.systemUptime;
            if (userActing(now) || (!SummitVeilWalkAll && (now - veil[i].last < 0.5 || now - veilAny < 0.03))) { SummitVeilSkipped++; return; }
            veil[i].last = veilAny = now;
            SummitVeilWalked++;
            break;
        }
    }
    tickle(self, cmd);
}

// [r33] The same for tracking areas: one dirty one anywhere (a row under the mouse, a view that moved) makes AppKit visit
// every view of the window, asking each for its hidden ancestors: 4-8 ms with all screens kept. A veiled screen is left
// out, its views stay marked, and `SummitVeilWalkSet(view, NO)` asks for a new round.
static void (*areas)(id, SEL, BOOL) = NULL;
static void (*markAreas)(id, SEL, NSUInteger) = NULL;
static ptrdiff_t areasView = 0;
long SummitVeilAreasSkipped = 0;
static void veilAreas(id self, SEL cmd, BOOL rects) {
    if (veilCount > 0 && NSThread.isMainThread) {
        NSView * __weak *slot = (NSView * __weak *)(void *)((char *)(__bridge void *)self + areasView);
        NSView *v = *slot;
        const void *p = (__bridge const void *)v;
        for (int i = 0; p && i < veilCount; i++) {
            if (veil[i].ptr != p) continue;
            if (veil[i].view != v) break;
            veil[i].areas |= rects ? 3 : 1;
            SummitVeilAreasSkipped++;
            return;
        }
    }
    areas(self, cmd, rects);
}
static void areasInstall(void) {
    Class c = NSClassFromString(@"_NSTrackingAreaAKViewHelper");
    Method m = c ? class_getInstanceMethod(c, NSSelectorFromString(@"updateTrackingAreasWithInvalidCursorRects:")) : NULL;
    Ivar iv = c ? class_getInstanceVariable(c, "_view") : NULL;
    Method d = class_getInstanceMethod(NSView.class, NSSelectorFromString(@"_setTrackingAreasDirty:"));
    if (!d || strcmp(method_getTypeEncoding(d), "v24@0:8Q16") != 0) return;
    if (!m || !iv || strcmp(method_getTypeEncoding(m), "v20@0:8B16") != 0 || strcmp(ivar_getTypeEncoding(iv), "@\"NSView\"") != 0) return;
    areasView = ivar_getOffset(iv);
    markAreas = (void (*)(id, SEL, NSUInteger))method_getImplementation(d);
    areas = (void (*)(id, SEL, BOOL))method_getImplementation(m);
    method_setImplementation(m, (IMP)veilAreas);
}
static void rectsAgain(NSView *v, NSWindow *w) {
    [w invalidateCursorRectsForView:v];
    for (NSView *s in v.subviews) rectsAgain(s, w);
}
static void areasAgain(NSView *v, int missed) {
    NSWindow *w = v.window;
    if (!w || !missed || !markAreas) return;
    if (missed & 2) rectsAgain(v, w);
    markAreas(v, NSSelectorFromString(@"_setTrackingAreasDirty:"), 1);   // this view, and the window: a new round
}

// [r33] Core Animation draws every layer marked out of date at the next commit, hidden or not: one click could redraw 300
// views of screens nobody sees. In a veiled screen a layer's drawing waits: a few at a time once the user is quiet, or
// all of a screen's at the moment it is shown (`SummitVeilWalkSet(view, NO)`).
static NSHashTable<CALayer *> *later;
static NSTimer *drainTimer;
static BOOL drawingVeiled = NO;
long SummitVeilDrawsHeld = 0;
static void (*layerDisplay)(CALayer *, SEL) = NULL;
static NSMutableDictionary<NSString *, NSNumber *> *drawn;   // diagnosis (SummitDrawnSinceLast)

static NSView *veiledAround(NSView *v) {
    for (; v; v = v.superview) {
        const void *p = (__bridge const void *)v;
        for (int i = 0; i < veilCount; i++) if (veil[i].ptr == p && veil[i].view == v) return v;
    }
    return nil;
}
static void drain(void);
static void drainAfter(double s) {
    if (drainTimer) return;
    drainTimer = [NSTimer scheduledTimerWithTimeInterval:s repeats:NO block:^(NSTimer *t) { drainTimer = nil; drain(); }];
}
static void drain(void) {
    if (userActing(NSProcessInfo.processInfo.systemUptime)) { drainAfter(0.3); return; }
    CFTimeInterval end = CACurrentMediaTime() + 0.0015;
    BOOL left = NO;
    drawingVeiled = YES;
    for (CALayer *l in later.allObjects) {
        if (CACurrentMediaTime() > end) { left = YES; break; }
        [later removeObject:l];
        [l setNeedsDisplay];
        [l displayIfNeeded];
    }
    drawingVeiled = NO;
    if (left) drainAfter(0.03);
}
/// A screen was shown: what waited in it is drawn in this commit.
static void drawShown(void) {
    for (CALayer *l in later.allObjects) {
        id d = l.delegate;
        if ([d isKindOfClass:NSView.class] && veiledAround(d)) continue;
        [later removeObject:l];
        [l setNeedsDisplay];
    }
}
static void veilDisplay(CALayer *self, SEL cmd) {
    if (veilCount > 0 && NSThread.isMainThread) {
        id d = self.delegate;
        NSView *v = !drawingVeiled || drawn ? ([d isKindOfClass:NSView.class] ? veiledAround(d) : nil) : nil;
        if (v && !drawingVeiled && (!SummitVeilWalkAll || userActing(NSProcessInfo.processInfo.systemUptime))) {
            [later addObject:self];
            SummitVeilDrawsHeld++;
            drainAfter(0.4);
            return;
        }
        if (drawn) {
            NSString *k = [NSStringFromClass([d class] ?: [self class]) stringByAppendingString:v ? [@" HIDDEN in " stringByAppendingString:NSStringFromClass(v.class)] : @""];
            drawn[k] = @(drawn[k].integerValue + 1);
        }
    }
    layerDisplay(self, cmd);
}
static void displayInstall(void) {
    Class c = NSClassFromString(@"NSViewBackingLayer");
    Method m = c ? class_getInstanceMethod(c, @selector(display)) : NULL;
    if (!m || strcmp(method_getTypeEncoding(m), "v16@0:8") != 0) return;
    later = [NSHashTable weakObjectsHashTable];
    layerDisplay = (void (*)(CALayer *, SEL))method_getImplementation(m);
    class_replaceMethod(c, @selector(display), (IMP)veilDisplay, method_getTypeEncoding(m));
}
void SummitVeilDraw(NS_NOESCAPE void (^block)(void)) {
    BOOL was = drawingVeiled;
    drawingVeiled = YES;
    block();
    drawingVeiled = was;
}
NSDictionary<NSString *, NSNumber *> *SummitDrawnSinceLast(void) {
    if (!drawn) drawn = [NSMutableDictionary new];
    NSDictionary *d = [drawn copy];
    [drawn removeAllObjects];
    return d;
}

void SummitVeilWalkInstall(void) {
    if (tickle || getenv("SUMMIT_VEILWALK_OFF")) return;
    Method m = class_getInstanceMethod(NSView.class, NSSelectorFromString(@"_recursiveTickleNeedsDisplay"));
    if (!m || strcmp(method_getTypeEncoding(m), "v16@0:8") != 0) return;   // another macOS: AppKit's own walk
    tickle = (void (*)(NSView *, SEL))method_getImplementation(m);
    method_setImplementation(m, (IMP)veilTickle);
    if (!getenv("SUMMIT_VEILAREAS_OFF")) areasInstall();
    if (!getenv("SUMMIT_VEILDRAW_OFF")) displayInstall();
}

void SummitVeilWalkSet(NSView *view, BOOL on) {
    const void *p = (__bridge const void *)view;
    int n = 0, missed = 0;
    for (int i = 0; i < veilCount; i++) {   // drops this view and the freed ones
        if (veil[i].ptr == p && veil[i].view == view) missed = veil[i].areas;
        if (veil[i].ptr == p || veil[i].view == nil) continue;
        if (n != i) { veil[n].view = veil[i].view; veil[n].ptr = veil[i].ptr; veil[n].last = veil[i].last; veil[n].areas = veil[i].areas; }
        n++;
    }
    for (int i = n; i < veilCount; i++) { veil[i].view = nil; veil[i].ptr = NULL; }
    veilCount = n;
    if (on && n < VEIL_MAX) { veil[n].view = view; veil[n].ptr = p; veil[n].last = 0; veil[n].areas = missed; veilCount = n + 1; }
    if (!on) { areasAgain(view, missed); drawShown(); }
}
