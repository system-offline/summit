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
#import <objc/message.h>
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
BOOL SummitVeilDrainPaused = NO;
long SummitVeilSkipped = 0, SummitVeilWalked = 0;
#define VEIL_MAX 64
static struct { __weak NSView *view; const void *ptr; double last; int areas; BOOL missed; } veil[VEIL_MAX];   // areas: 1 = tracking areas not kept up, 2 = cursor rects neither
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

static void (*layerDisplay)(CALayer *, SEL) = NULL;
static void drainAfter(double s);
static void veilTickle(NSView *self, SEL cmd) {
    if (veilCount > 0 && NSThread.isMainThread) {
        const void *p = (__bridge const void *)self;
        for (int i = 0; i < veilCount; i++) {
            if (veil[i].ptr != p) continue;
            if (veil[i].view != self) break;   // a freed view's address, used again
            double now = NSProcessInfo.processInfo.systemUptime;
            if (userActing(now) || (!SummitVeilWalkAll && (now - veil[i].last < 0.5 || now - veilAny < 0.03))) { SummitVeilSkipped++; veil[i].missed = YES; if (layerDisplay) drainAfter(0.2); return; }
            veil[i].last = veilAny = now;
            veil[i].missed = NO;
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
static Ivar areasViewIvar = NULL;
static SEL areasViewSel = NULL;
static BOOL areasUsesWeakIvar = NO;
static ptrdiff_t areasViewOffset = 0;
long SummitVeilAreasSkipped = 0;

static BOOL ivarIsWeak(Class cls, Ivar iv) {
    if (!cls || !iv) return NO;
    ptrdiff_t target = ivar_getOffset(iv);
    Class cur = cls;
    while (cur && cur != Nil) {
        const uint8_t *layout = class_getWeakIvarLayout(cur);
        if (layout) {
            Class sup = class_getSuperclass(cur);
            size_t supSize = sup ? class_getInstanceSize(sup) : 0;
            size_t ptrSize = sizeof(void *);
            ptrdiff_t base = (ptrdiff_t)(((supSize + ptrSize - 1) / ptrSize) * ptrSize);
            ptrdiff_t word = 0;
            const uint8_t *p = layout;
            while (*p) {
                uint8_t skip = (*p >> 4) & 0x0F;
                uint8_t scan = *p & 0x0F;
                word += skip;
                for (uint8_t k = 0; k < scan; k++, word++) {
                    if (base + word * (ptrdiff_t)ptrSize == target) return YES;
                }
                p++;
            }
        }
        cur = class_getSuperclass(cur);
    }
    return NO;
}

BOOL SummitObjCDebugIsIvarWeak(Class cls, const char *ivarName) {
    Ivar iv = (cls && ivarName) ? class_getInstanceVariable(cls, ivarName) : NULL;
    return ivarIsWeak(cls, iv);
}

BOOL SummitVeilAreasUsesWeakIvar(void) {
    return areasUsesWeakIvar;
}

static void veilAreas(id self, SEL cmd, BOOL rects) {
    if (veilCount > 0 && NSThread.isMainThread) {
        id obj = nil;
        if (areasViewSel) {
            obj = ((id (*)(id, SEL))objc_msgSend)(self, areasViewSel);
        } else if (areasUsesWeakIvar) {
            NSView * __weak *slot = (NSView * __weak *)(void *)((char *)(__bridge void *)self + areasViewOffset);
            obj = *slot;
        } else if (areasViewIvar) {
            obj = object_getIvar(self, areasViewIvar);
        }
        NSView *v = [obj isKindOfClass:NSView.class] ? (NSView *)obj : nil;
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
    if (!m || strcmp(method_getTypeEncoding(m), "v20@0:8B16") != 0) return;
    SEL vs = @selector(view);
    if ([c instancesRespondToSelector:vs]) {
        areasViewSel = vs;
    } else if (iv && strcmp(ivar_getTypeEncoding(iv), "@\"NSView\"") == 0) {
        areasViewIvar = iv;
        areasViewOffset = ivar_getOffset(iv);
        areasUsesWeakIvar = ivarIsWeak(c, iv);
    } else {
        return;
    }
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
static NSHashTable<CALayer *> *partly;   // drawn while hidden and clipped by the window
static NSHashTable<CALayer *> *drawnClean;   // layers that finished a non-hidden, unclipped display
static void notePartly(CALayer *l, NSView *v);
static BOOL drawingVeiled = NO;
long SummitVeilDrawsHeld = 0;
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
    if (SummitVeilDrainPaused || drainTimer) return;
    drainTimer = [NSTimer scheduledTimerWithTimeInterval:s repeats:NO block:^(NSTimer *t) { drainTimer = nil; drain(); }];
}
void SummitVeilSetDrainPaused(BOOL paused) {
    BOOL was = SummitVeilDrainPaused;
    SummitVeilDrainPaused = paused;
    if (was && !paused && NSThread.isMainThread) {
        BOOL hasMissed = NO;
        for (int i = 0; i < veilCount; i++) {
            if (veil[i].missed && veil[i].view) { hasMissed = YES; break; }
        }
        if (hasMissed || later.count > 0) { drainAfter(0.05); }
    }
}
static void drain(void) {
    if (SummitVeilDrainPaused) { return; }
    // Slices of 1.5 ms: a short pause is enough (after `userActing`'s 0.35 s a set full of clicks never caught up).
    double now = NSProcessInfo.processInfo.systemUptime;
    NSEvent *e = NSApp.currentEvent;
    if (now < actingUntil || NSEvent.pressedMouseButtons != 0 || (e && now - e.timestamp < 0.12)) { drainAfter(0.05); return; }
    // First what the skipped walks left: views marked out of date whose layers don't know yet. One screen per slice.
    for (int i = 0; i < veilCount; i++) {
        NSView *v = veil[i].view;
        if (!veil[i].missed || !v) continue;
        veil[i].missed = NO;
        veil[i].last = now;
        if (v.window) { tickle(v, NSSelectorFromString(@"_recursiveTickleNeedsDisplay")); }
        drainAfter(0.012);
        return;
    }
    CFTimeInterval end = CACurrentMediaTime() + 0.0015;
    BOOL left = NO;
    drawingVeiled = YES;
    @try {
        for (CALayer *l in later.allObjects) {
            if (CACurrentMediaTime() > end) { left = YES; break; }
            [later removeObject:l];
            id d = l.delegate;
            if ([d isKindOfClass:NSView.class] && ((NSView *)d).isHiddenOrHasHiddenAncestor) {
                ((NSView *)d).needsDisplay = YES;
                continue;
            }
            [l setNeedsDisplay];
            [l displayIfNeeded];
        }
    } @finally {
        drawingVeiled = NO;
    }
    if (left) drainAfter(0.01);
}
/// A screen was shown: what waited in it is drawn in this commit.
static void drawShown(void) {
    for (CALayer *l in later.allObjects) {
        id d = l.delegate;
        if ([d isKindOfClass:NSView.class]) {
            NSView *nv = (NSView *)d;
            if (veiledAround(nv) != nil) continue;
            [later removeObject:l];
            if (nv.isHiddenOrHasHiddenAncestor) {
                nv.needsDisplay = YES;
            } else {
                [l setNeedsDisplay];
                nv.needsDisplay = YES;
            }
        } else {
            [later removeObject:l];
            [l setNeedsDisplay];
        }
    }
}
static void veilDisplay(CALayer *self, SEL cmd) {
    id d = self.delegate;
    NSView *nv = [d isKindOfClass:NSView.class] ? (NSView *)d : nil;
    if (veilCount > 0 && NSThread.isMainThread) {
        NSView *v = nv ? veiledAround(nv) : nil;
        if (v && !drawingVeiled && (!SummitVeilWalkAll || userActing(NSProcessInfo.processInfo.systemUptime))) {
            if (drawnClean) [drawnClean removeObject:self];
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
    if (NSThread.isMainThread && partly && nv) notePartly(self, nv);
    layerDisplay(self, cmd);
    if (NSThread.isMainThread && drawnClean) {
        if (nv && nv.window && !nv.isHiddenOrHasHiddenAncestor && !NSIsEmptyRect(nv.bounds) && (!partly || ![partly containsObject:self])) {
            [drawnClean addObject:self];
        } else {
            [drawnClean removeObject:self];
        }
    }
}

// [r33] Moving a parent (the sidebar closing) tells every view below it that its visible part changed, and AppKit then
// draws each one again. A view that lies wholly inside its hidden screen was drawn whole and is shown whole again, so
// there is nothing to draw. Left to AppKit: anything clipped, large (drawn in parts), deferred, undrawn, or last drawn while clipped.
static void (*layerVisibleRect)(CALayer *, SEL) = NULL;
long SummitVeilMovesSkipped = 0;
static BOOL wholeInVeiled(NSView *v) {
    NSRect r = v.bounds;
    if (r.size.height > 200 || NSIsEmptyRect(r)) return NO;
    for (NSView *u = v; u; u = u.superview) {
        if (u != v && !NSContainsRect(NSInsetRect(u.bounds, -0.5, -0.5), r)) return NO;
        const void *p = (__bridge const void *)u;
        for (int i = 0; i < veilCount; i++) if (veil[i].ptr == p && veil[i].view == u) return YES;
        if (u.superview) r = [u convertRect:r toView:u.superview];
    }
    return NO;
}
static void veilVisibleRect(CALayer *self, SEL cmd) {
    if (veilCount > 0 && NSThread.isMainThread) {
        id d = self.delegate;
        if ([d isKindOfClass:NSView.class] && ![partly containsObject:self] && ![later containsObject:self] && [drawnClean containsObject:self] && wholeInVeiled(d)) {
            SummitVeilMovesSkipped++;
            return;
        }
    }
    layerVisibleRect(self, cmd);
}
static void notePartly(CALayer *l, NSView *v) {
    if (![v isKindOfClass:NSView.class]) return;
    BOOL part = veilCount > 0 && NSThread.isMainThread && veiledAround(v) != nil && !NSContainsRect(NSInsetRect(v.visibleRect, -0.5, -0.5), v.bounds);
    if (part) [partly addObject:l]; else if (partly.count) [partly removeObject:l];
}
static void movesInstall(void) {
    SEL sel = NSSelectorFromString(@"NS_viewVisibleRectDidChange");
    Class c = NSClassFromString(@"NSViewBackingLayer");
    Method m = c ? class_getInstanceMethod(c, sel) : NULL;
    if (!m || strcmp(method_getTypeEncoding(m), "v16@0:8") != 0) return;
    partly = [NSHashTable weakObjectsHashTable];
    drawnClean = [NSHashTable weakObjectsHashTable];
    layerVisibleRect = (void (*)(CALayer *, SEL))method_getImplementation(m);
    class_replaceMethod(c, sel, (IMP)veilVisibleRect, method_getTypeEncoding(m));
}
static void displayInstall(void) {
    Class c = NSClassFromString(@"NSViewBackingLayer");
    Method m = c ? class_getInstanceMethod(c, @selector(display)) : NULL;
    if (!m || strcmp(method_getTypeEncoding(m), "v16@0:8") != 0) return;
    later = [NSHashTable weakObjectsHashTable];
    layerDisplay = (void (*)(CALayer *, SEL))method_getImplementation(m);
    class_replaceMethod(c, @selector(display), (IMP)veilDisplay, method_getTypeEncoding(m));
}

// Veiled screens hide via CALayer while NSView.isHidden stays NO, so NSToolTipManager still tries to display their tooltips.
static void (*tipDisplay)(id, SEL, id) = NULL;
static void (*tipEntered)(id, SEL, id, id, id) = NULL;
long SummitVeilTipsSkipped = 0;

static BOOL tipIsVeiled(id tip) {
    if (veilCount <= 0 || !NSThread.isMainThread || !tip) return NO;
    SEL viewSel = @selector(view);
    if (![tip respondsToSelector:viewSel]) return NO;
    id v = ((id (*)(id, SEL))objc_msgSend)(tip, viewSel);
    return [v isKindOfClass:NSView.class] && veiledAround((NSView *)v) != nil;
}

static void veilTipDisplay(id self, SEL cmd, id tip) {
    if (tipIsVeiled(tip)) { SummitVeilTipsSkipped++; return; }
    tipDisplay(self, cmd, tip);
}

static void veilTipEntered(id self, SEL cmd, id tip, id window, id event) {
    if (tipIsVeiled(tip)) { SummitVeilTipsSkipped++; return; }
    tipEntered(self, cmd, tip, window, event);
}

static void tooltipInstall(void) {
    Class c = NSClassFromString(@"NSToolTipManager");
    if (!c) return;
    Method d = class_getInstanceMethod(c, NSSelectorFromString(@"displayToolTip:"));
    if (d && strcmp(method_getTypeEncoding(d), "v24@0:8@16") == 0) {
        tipDisplay = (void (*)(id, SEL, id))method_getImplementation(d);
        method_setImplementation(d, (IMP)veilTipDisplay);
    }
    Method e = class_getInstanceMethod(c, NSSelectorFromString(@"mouseEnteredToolTip:inWindow:withEvent:"));
    if (e && strcmp(method_getTypeEncoding(e), "v40@0:8@16@24@32") == 0) {
        tipEntered = (void (*)(id, SEL, id, id, id))method_getImplementation(e);
        method_setImplementation(e, (IMP)veilTipEntered);
    }
}

static void dismissOpenToolTips(void) {
    if (!NSThread.isMainThread) return;
    Class c = NSClassFromString(@"NSToolTipManager");
    SEL sharedSel = NSSelectorFromString(@"sharedToolTipManager");
    SEL orderOutSel = NSSelectorFromString(@"orderOutToolTipsImmediately:");
    if (!c || ![c respondsToSelector:sharedSel]) return;
    id mgr = ((id (*)(Class, SEL))objc_msgSend)(c, sharedSel);
    if (!mgr || ![mgr respondsToSelector:orderOutSel]) return;
    SEL normalSel = NSSelectorFromString(@"isNormalToolTipVisible");
    SEL expSel = NSSelectorFromString(@"isExpansionToolTipVisible");
    BOOL visible = NO;
    if ([mgr respondsToSelector:normalSel]) visible = ((BOOL (*)(id, SEL))objc_msgSend)(mgr, normalSel);
    if (!visible && [mgr respondsToSelector:expSel]) visible = ((BOOL (*)(id, SEL))objc_msgSend)(mgr, expSel);
    if (visible) ((void (*)(id, SEL, BOOL))objc_msgSend)(mgr, orderOutSel, YES);
}

void SummitVeilDraw(NS_NOESCAPE void (^block)(void)) {
    BOOL was = drawingVeiled;
    drawingVeiled = YES;
    @try {
        block();
    } @finally {
        drawingVeiled = was;
    }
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
    if (layerDisplay && !getenv("SUMMIT_VEILMOVES_OFF")) movesInstall();
    if (!getenv("SUMMIT_VEILTIPS_OFF")) tooltipInstall();
}

BOOL SummitVeilIsVeiled(NSView *view) {
    return veilCount > 0 && NSThread.isMainThread && veiledAround(view) != nil;
}

void SummitVeilWalkSet(NSView *view, BOOL on) {
    const void *p = (__bridge const void *)view;
    int n = 0, missed = 0;
    BOOL missedTickle = NO;
    for (int i = 0; i < veilCount; i++) {   // drops this view and the freed ones
        if (veil[i].ptr == p && veil[i].view == view) { missed = veil[i].areas; missedTickle = veil[i].missed; }
        if (veil[i].ptr == p || veil[i].view == nil) continue;
        if (n != i) { veil[n].view = veil[i].view; veil[n].ptr = veil[i].ptr; veil[n].last = veil[i].last; veil[n].areas = veil[i].areas; veil[n].missed = veil[i].missed; }
        n++;
    }
    for (int i = n; i < veilCount; i++) { veil[i].view = nil; veil[i].ptr = NULL; }
    veilCount = n;
    if (on && n < VEIL_MAX) { veil[n].view = view; veil[n].ptr = p; veil[n].last = 0; veil[n].areas = missed; veil[n].missed = missedTickle; veilCount = n + 1; }
    if (on) {
        dismissOpenToolTips();
    } else {
        areasAgain(view, missed);
        if (missedTickle && tickle && view.window) {
            tickle(view, NSSelectorFromString(@"_recursiveTickleNeedsDisplay"));
        }
        drawShown();
    }
}
