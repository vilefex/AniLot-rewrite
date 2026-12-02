// iOS host for AniLot.
//
// UIKit must own the process run loop. GPUI's embedded iOS entry point returns
// after registering its application, so calling it directly from main() would
// make the process exit immediately with status 0.

#import <Foundation/Foundation.h>
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#include <stdbool.h>

extern void anilot_ios_main(void);
extern void *gpui_ios_get_window(void);
extern bool gpui_ios_request_frame(void *window);
extern void gpui_ios_set_frame_waker(
    void *window,
    void (*waker)(void *context),
    void *context
);

extern void gpui_ios_will_enter_foreground(void *app);
extern void gpui_ios_did_become_active(void *app);
extern void gpui_ios_will_resign_active(void *app);
extern void gpui_ios_did_enter_background(void *app);
extern void gpui_ios_will_terminate(void *app);

@interface AniLotAppDelegate : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) CADisplayLink *displayLink;
@property(nonatomic, assign) void *gpuiWindow;
@end

static void AniLotResumeFrames(void *context) {
    if (context == NULL) {
        return;
    }

    AniLotAppDelegate *delegate = (__bridge AniLotAppDelegate *)context;
    delegate.displayLink.paused = NO;
}

@implementation AniLotAppDelegate

- (BOOL)application:(UIApplication *)application
    didFinishLaunchingWithOptions:(NSDictionary *)launchOptions {
    (void)application;
    (void)launchOptions;

    NSLog(@"AniLot: starting GPUI on the UIKit main run loop");
    anilot_ios_main();
    [self startDisplayLink];
    return YES;
}

- (void)startDisplayLink {
    self.gpuiWindow = gpui_ios_get_window();
    if (self.gpuiWindow == NULL) {
        NSLog(@"AniLot: GPUI did not create an iOS window");
        return;
    }

    if (self.displayLink == nil) {
        self.displayLink = [CADisplayLink displayLinkWithTarget:self
                                                       selector:@selector(renderFrame)];
        [self.displayLink addToRunLoop:[NSRunLoop mainRunLoop]
                               forMode:NSRunLoopCommonModes];
    }

    gpui_ios_set_frame_waker(self.gpuiWindow,
                             AniLotResumeFrames,
                             (__bridge void *)self);
    [self renderFrame];
}

- (void)renderFrame {
    if (self.gpuiWindow == NULL || self.displayLink == nil) {
        return;
    }

    // GPUI reports whether it needs another frame. Pause while idle; its waker
    // resumes CADisplayLink when UI state, animation or text input changes.
    if (!gpui_ios_request_frame(self.gpuiWindow)) {
        self.displayLink.paused = YES;
    }
}

- (void)applicationWillEnterForeground:(UIApplication *)application {
    (void)application;
    gpui_ios_will_enter_foreground(NULL);
    [self startDisplayLink];
}

- (void)applicationDidBecomeActive:(UIApplication *)application {
    (void)application;
    gpui_ios_did_become_active(NULL);
    self.displayLink.paused = NO;
    [self renderFrame];
}

- (void)applicationWillResignActive:(UIApplication *)application {
    (void)application;
    gpui_ios_will_resign_active(NULL);
}

- (void)applicationDidEnterBackground:(UIApplication *)application {
    (void)application;
    gpui_ios_did_enter_background(NULL);

    if (self.gpuiWindow != NULL) {
        gpui_ios_set_frame_waker(self.gpuiWindow, NULL, NULL);
    }
    [self.displayLink invalidate];
    self.displayLink = nil;
}

- (void)applicationWillTerminate:(UIApplication *)application {
    (void)application;
    gpui_ios_will_terminate(NULL);

    if (self.gpuiWindow != NULL) {
        gpui_ios_set_frame_waker(self.gpuiWindow, NULL, NULL);
    }
    [self.displayLink invalidate];
    self.displayLink = nil;
}

@end

int main(int argc, char *argv[]) {
    @autoreleasepool {
        NSArray<NSString *> *directories =
            NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory,
                                                NSUserDomainMask,
                                                YES);
        NSString *baseDirectory = directories.firstObject;
        NSString *dataDirectory =
            [baseDirectory stringByAppendingPathComponent:@"AniLot"];

        NSError *error = nil;
        [[NSFileManager defaultManager]
            createDirectoryAtPath:dataDirectory
      withIntermediateDirectories:YES
                       attributes:nil
                            error:&error];

        if (error != nil) {
            NSLog(@"AniLot: failed to create data directory: %@", error);
        } else {
            setenv("ANILOT_DATA_DIR", dataDirectory.UTF8String, 1);
        }

        // Do not return from main after starting Rust. UIApplicationMain owns
        // the process and keeps UIKit's event loop alive for the lifetime of
        // the app.
        return UIApplicationMain(argc,
                                 argv,
                                 nil,
                                 NSStringFromClass([AniLotAppDelegate class]));
    }
}
