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
