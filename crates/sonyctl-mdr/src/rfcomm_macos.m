#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>

// IOBluetooth delivers RFCOMM callbacks only on the main thread. Callers on
// another thread (the menu bar app) wait on a condition while AppKit runs the
// main loop; callers on the main thread (command-line tools) pump it here.
@interface SonyCtlRfcomm : NSObject <IOBluetoothRFCOMMChannelDelegate>
@property IOBluetoothRFCOMMChannel *channel;
@property NSCondition *changed;
@property NSMutableData *received;
@property BOOL opened;
@property BOOL closed;
@property IOReturn status;
@end

@implementation SonyCtlRfcomm
- (instancetype)init {
    if ((self = [super init])) {
        _changed = [NSCondition new];
        _received = [NSMutableData data];
    }
    return self;
}
- (void)signal:(void (^)(void))change {
    [self.changed lock];
    change();
    [self.changed broadcast];
    [self.changed unlock];
}
- (void)rfcommChannelOpenComplete:(IOBluetoothRFCOMMChannel *)channel status:(IOReturn)error {
    [self signal:^{ self.status = error; self.opened = YES; }];
}
- (void)rfcommChannelData:(IOBluetoothRFCOMMChannel *)channel data:(void *)data length:(size_t)length {
    [self signal:^{ [self.received appendBytes:data length:length]; }];
}
- (void)rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)channel {
    [self signal:^{ self.closed = YES; }];
}
- (void)wait:(NSTimeInterval)seconds until:(BOOL (^)(void))done {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:seconds];
    if (NSThread.isMainThread) {
        while (!done() && deadline.timeIntervalSinceNow > 0) {
            @autoreleasepool {
                // Returns immediately if the loop has no sources; avoid spinning.
                if (CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, true) == kCFRunLoopRunFinished)
                    [NSThread sleepForTimeInterval:0.01];
            }
        }
        return;
    }
    [self.changed lock];
    while (!done() && [self.changed waitUntilDate:deadline]) {}
    [self.changed unlock];
}
@end

static void on_main(void (^block)(void)) {
    if (NSThread.isMainThread) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

static void shut(SonyCtlRfcomm *link) {
    on_main(^{
        [link.channel setDelegate:nil];
        [link.channel closeChannel];
        link.channel = nil;
    });
}

// Returns a retained connection released by sonyctl_rfcomm_close, or NULL with
// *error set. Never pages a disconnected headset. A refused channel produces no
// callback at all, so refusal is indistinguishable from kIOReturnTimeout.
void *sonyctl_rfcomm_open(const char *address, uint8_t channelID, double timeout, int *error) {
    @autoreleasepool {
        NSString *mac = [NSString stringWithUTF8String:address];
        SonyCtlRfcomm *link = [SonyCtlRfcomm new];
        __block IOReturn result = kIOReturnSuccess;
        on_main(^{
            IOBluetoothDevice *device = [IOBluetoothDevice deviceWithAddressString:mac];
            if (!device || ![device isConnected]) { result = kIOReturnNotAttached; return; }
            IOBluetoothRFCOMMChannel *channel = nil;
            result = [device openRFCOMMChannelAsync:&channel withChannelID:channelID delegate:link];
            link.channel = channel;
        });
        if (result == kIOReturnSuccess) {
            [link wait:timeout until:^BOOL { return link.opened || link.closed; }];
            result = link.closed ? kIOReturnNotOpen : (link.opened ? link.status : kIOReturnTimeout);
        }
        if (result != kIOReturnSuccess) { shut(link); *error = result; return NULL; }
        return (void *)CFBridgingRetain(link);
    }
}

int sonyctl_rfcomm_write(void *handle, const uint8_t *data, size_t length) {
    @autoreleasepool {
        SonyCtlRfcomm *link = (__bridge SonyCtlRfcomm *)handle;
        __block IOReturn result = kIOReturnSuccess;
        on_main(^{
            size_t sent = 0;
            while (sent < length && result == kIOReturnSuccess) {
                uint16_t count = link.closed ? 0 : (uint16_t)MIN(length - sent, (size_t)[link.channel getMTU]);
                if (!count) { result = kIOReturnNotOpen; return; }
                result = [link.channel writeSync:(void *)(data + sent) length:count];
                sent += count;
            }
        });
        return result;
    }
}

// Bytes copied, 0 on timeout, or -1 once the channel has closed.
long sonyctl_rfcomm_read(void *handle, uint8_t *out, size_t capacity, double timeout) {
    @autoreleasepool {
        SonyCtlRfcomm *link = (__bridge SonyCtlRfcomm *)handle;
        [link wait:timeout until:^BOOL { return link.received.length > 0 || link.closed; }];
        [link.changed lock];
        size_t count = MIN(capacity, link.received.length);
        [link.received getBytes:out length:count];
        [link.received replaceBytesInRange:NSMakeRange(0, count) withBytes:NULL length:0];
        BOOL closed = link.closed;
        [link.changed unlock];
        return count ? (long)count : (closed ? -1 : 0);
    }
}

void sonyctl_rfcomm_close(void *handle) {
    @autoreleasepool { shut(CFBridgingRelease(handle)); }
}
