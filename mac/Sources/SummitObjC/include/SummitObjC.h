#import <AppKit/AppKit.h>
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
NS_ASSUME_NONNULL_BEGIN
/// [uifix] Layout tracer (UI performance tests, `SUMMIT_LAYOUT_TRACE=1`): counts, per view class, the AppKit layout
/// work requests (`setNeedsLayout:YES`, `invalidateIntrinsicContentSize`). Installed once; counting is a dictionary
/// bump on the main thread. Hosting-view layout passes are counted by the test harness's own NSHostingView subclass.
void SummitLayoutTraceInstall(void);
/// Counts since the last reset: keys "needsLayout:<Class>", "intrinsic:<Class>".
NSDictionary<NSString *, NSNumber *> *SummitLayoutTraceCounts(void);
void SummitLayoutTraceReset(void);
/// One call stack per key (the first one seen since the last reset), for diagnosis.
NSDictionary<NSString *, NSString *> *SummitLayoutTraceStacks(void);
NS_ASSUME_NONNULL_END
NS_ASSUME_NONNULL_BEGIN
/// [int] UI QA only: `-[NSSound play]` becomes a counted no-op (one call stack kept per call site). With the app's
/// `Beep.play` and the `noResponderFor:` replacement (UIQAEnv) and every player muted under SUMMIT_UIQA, a test run
/// makes no sound.
void SummitSilenceSounds(void);
NSInteger SummitSilencedSoundCount(void);
/// "call site: first frames" per distinct call site.
NSArray<NSString *> *SummitSilencedSoundSites(void);
NS_ASSUME_NONNULL_END

/// [r31] Before each display pass AppKit walks every view of the window (-[NSView _recursiveTickleNeedsDisplay]), the
/// kept screens under the shown one too: more than half of the main thread's commit work per keystroke. The walk skips
/// the views given here while the user acts, and otherwise takes one of them per pass, twice a second each, so what
/// changed in them is drawn before they are shown. Off (0) = AppKit's own walk. Main thread only.
void SummitVeilWalkInstall(void);
/// A change on screen that no key or click of this app made (a controller, a deck switch): hidden screens wait.
void SummitVeilActing(double seconds);
void SummitVeilWalkSet(NSView * _Nonnull view, BOOL veiled);
BOOL SummitVeilIsVeiled(NSView * _Nonnull view);
/// Every veiled view in the next walks (launch warm-ups draw hidden screens).
extern BOOL SummitVeilWalkAll;
/// Pause background veiled-screen redraw drains during Live Mode / active playback (ADR-0014).
extern BOOL SummitVeilDrainPaused;
void SummitVeilSetDrainPaused(BOOL paused);
/// Subtrees skipped / walked (tests).
extern long SummitVeilSkipped, SummitVeilWalked, SummitVeilAreasSkipped, SummitVeilDrawsHeld, SummitVeilMovesSkipped, SummitVeilTipsSkipped;
/// Drawing inside a veiled view, on purpose and now (rows made ready before they are shown).
void SummitVeilDraw(NS_NOESCAPE void (^ _Nonnull block)(void));
/// Diagnosis: layers drawn since the last call, by view class ("HIDDEN in …": in a kept screen not shown).
NSDictionary<NSString *, NSNumber *> * _Nonnull SummitDrawnSinceLast(void);
/// Runtime weak-ivar inspection helpers (tests).
BOOL SummitObjCDebugIsIvarWeak(Class _Nonnull cls, const char * _Nonnull ivarName);
BOOL SummitVeilAreasUsesWeakIvar(void);
