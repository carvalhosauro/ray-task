#import <AppKit/AppKit.h>

void ray_task_set_dock_icon(const unsigned char *png, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:png length:length];
        NSApp.applicationIconImage = [[NSImage alloc] initWithData:data];
    }
}
