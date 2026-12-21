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
static NSMutableDictionary<NSString *, NSNumber *> *traceCounts;
static NSMutableDictionary<NSString *, NSString *> *traceStacks;
static void traceBump(NSString *kind, id view) {
    if (![NSThread isMainThread]) return;
    NSString *k = [NSString stringWithFormat:@"%@:%@", kind, NSStringFromClass([view class])];
    traceCounts[k] = @(traceCounts[k].integerValue + 1);
    // [aksearch] Stacks only when asked (UIQA_STACKS): callStackSymbols symbolicates on the main thread (20-60 ms the first
    // time per class), which the zero-lag proof measured as app lag (e.g. "typing" hangs in becomeFirstResponder).
    static int wantStacks = -1;
    if (wantStacks < 0) { const char *lt = getenv("SUMMIT_LAYOUT_TRACE"); wantStacks = getenv("UIQA_STACKS") != NULL || (lt && strcmp(lt, "stacks") == 0); }
    if (wantStacks && !traceStacks[k]) {
        NSArray *s = [NSThread callStackSymbols];
        traceStacks[k] = [[s subarrayWithRange:NSMakeRange(0, MIN((NSUInteger)28, s.count))] componentsJoinedByString:@"\n"];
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
NSDictionary<NSString *, NSString *> *SummitLayoutTraceStacks(void) { return traceStacks ? [traceStacks copy] : @{}; }
void SummitLayoutTraceReset(void) { [traceCounts removeAllObjects]; [traceStacks removeAllObjects]; }
