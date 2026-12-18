#import <Foundation/Foundation.h>
NS_ASSUME_NONNULL_BEGIN
/// Runs `block`; returns the Objective-C exception it raised (nil if none). Swift can't catch NSException; the UI-test
/// driver wraps AppKit calls with it so an exception becomes a failed check instead of a silently lost task.
NSException * _Nullable SummitTryObjC(NS_NOESCAPE void (^block)(void));
NS_ASSUME_NONNULL_END
NS_ASSUME_NONNULL_BEGIN
/// Logs every Objective-C exception when it's thrown (name, reason, a few frames) to stderr. UI tests only.
void SummitLogObjCExceptions(void);
NS_ASSUME_NONNULL_END
