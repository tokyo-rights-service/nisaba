// Standalone Finder service. Deliver all file URLs to GPUI's openURLs:
// handler together, including when the app is already running.
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>

@interface NisabaFinder : NSObject
@property (nonatomic) NSUInteger pending;
@end

@implementation NisabaFinder
- (void)openInNisaba:(NSPasteboard *)board userData:(NSString *)data error:(NSString **)error {
    NSDictionary *types = @{NSPasteboardURLReadingFileURLsOnlyKey: @YES};
    NSArray<NSURL *> *urls = [board readObjectsForClasses:@[NSURL.class] options:types];
    NSBundle *service = NSBundle.mainBundle;
    NSURL *app = [NSURL URLWithString:[service objectForInfoDictionaryKey:@"NisabaApplicationURL"]];
    if (!urls.count || !app.isFileURL ||
        ![[NSBundle bundleWithURL:app].bundleIdentifier isEqualToString:@"jp.tokyorightsservice.nisaba.dev"]) {
        if (error) *error = @"選択項目または nisaba の場所を確認してください";
        return;
    }
    self.pending++;
    NSWorkspaceOpenConfiguration *config = NSWorkspaceOpenConfiguration.configuration;
    config.addsToRecentItems = NO;
    [NSWorkspace.sharedWorkspace openURLs:urls withApplicationAtURL:app configuration:config
                       completionHandler:^(NSRunningApplication *opened, NSError *failure) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (failure) {
                [NSApplication sharedApplication];
                NSAlert *alert = [NSAlert new];
                alert.messageText = @"nisaba で開けませんでした";
                [alert runModal];
            }
            self.pending--;
        });
    }];
}
@end

int main(void) {
    @autoreleasepool {
        NisabaFinder *provider = [NisabaFinder new];
        NSString *port = NSBundle.mainBundle.bundleIdentifier;
        NSRegisterServicesProvider(provider, port);
        // Remain available for repeated selections during launch, then exit.
        do {
            @autoreleasepool {
                [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:10]];
            }
        } while (provider.pending);
        NSUnregisterServicesProvider(port);
    }
    return 0;
}
