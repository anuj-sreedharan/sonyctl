#import <AppKit/AppKit.h>

static void (*actionCallback)(int);

@interface SonyCtlDelegate : NSObject <NSApplicationDelegate>
@property NSStatusItem *status;
@property NSMenuItem *nameItem;
@property NSMenuItem *connectionItem;
@property NSMenuItem *batteryItem;
@property NSMenuItem *messageItem;
@property NSMenuItem *connectItem;
@property NSMenuItem *disconnectItem;
@end

static SonyCtlDelegate *delegate;
static NSDictionary *pendingUpdate;

@implementation SonyCtlDelegate
- (NSMenuItem *)label:(NSString *)title menu:(NSMenu *)menu {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
    [menu addItem:item];
    return item;
}
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.status = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    self.status.button.title = @"Sony …";
    self.status.button.accessibilityLabel = @"Sony headset status";
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    self.nameItem = [self label:@"Sony headset" menu:menu];
    self.connectionItem = [self label:@"Reading status…" menu:menu];
    self.batteryItem = [self label:@"Battery: unknown" menu:menu];
    self.messageItem = [self label:@"" menu:menu];
    self.messageItem.hidden = YES;
    [menu addItem:[NSMenuItem separatorItem]];
    self.connectItem = [[NSMenuItem alloc] initWithTitle:@"Connect" action:@selector(connect:) keyEquivalent:@""];
    self.connectItem.target = self;
    self.disconnectItem = [[NSMenuItem alloc] initWithTitle:@"Disconnect" action:@selector(disconnect:) keyEquivalent:@""];
    self.disconnectItem.target = self;
    self.connectItem.enabled = NO;
    self.disconnectItem.enabled = NO;
    [menu addItem:self.connectItem];
    [menu addItem:self.disconnectItem];
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *settings = [[NSMenuItem alloc] initWithTitle:@"Bluetooth Settings…" action:@selector(settings:) keyEquivalent:@""];
    settings.target = self;
    [menu addItem:settings];
    NSMenuItem *quit = [[NSMenuItem alloc] initWithTitle:@"Quit sonyctl" action:@selector(terminate:) keyEquivalent:@"q"];
    quit.target = NSApp;
    [menu addItem:quit];
    self.status.menu = menu;
    if (pendingUpdate) { [self update:pendingUpdate]; pendingUpdate = nil; }
}
- (void)connect:(id)sender { actionCallback(1); }
- (void)disconnect:(id)sender { actionCallback(2); }
- (void)settings:(id)sender {
    [[NSWorkspace sharedWorkspace] openURL:[NSURL URLWithString:@"x-apple.systempreferences:com.apple.Bluetooth"]];
}
- (void)update:(NSDictionary *)value {
    if (!self.status) { pendingUpdate = value; return; }
    NSDictionary *snapshot = value[@"snapshot"];
    if ([snapshot isKindOfClass:[NSDictionary class]]) {
        NSString *name = snapshot[@"alias"];
        if (![name isKindOfClass:[NSString class]]) name = snapshot[@"name"];
        self.nameItem.title = [name isKindOfClass:[NSString class]] ? name : @"Sony headset";
        id connectedValue = snapshot[@"connected"];
        BOOL known = [connectedValue isKindOfClass:[NSNumber class]];
        BOOL connected = known && [connectedValue boolValue];
        self.connectionItem.title = known ? (connected ? @"Connected" : @"Disconnected") : @"Connection unknown";
        self.connectItem.enabled = known && !connected;
        self.disconnectItem.enabled = known && connected;
        NSDictionary *battery = snapshot[@"battery"];
        NSNumber *percent = [battery isKindOfClass:[NSDictionary class]] ? battery[@"percent"] : nil;
        self.batteryItem.title = percent ? [NSString stringWithFormat:@"Battery: %@%%", percent] : @"Battery: unavailable";
        self.status.button.title = percent ? [NSString stringWithFormat:@"Sony %@%%", percent] : (connected ? @"Sony" : @"Sony ○");
        self.status.button.toolTip = [NSString stringWithFormat:@"%@ — %@ — %@", self.nameItem.title, self.connectionItem.title, self.batteryItem.title];
        self.messageItem.hidden = YES;
        NSArray *errors = snapshot[@"errors"];
        if ([errors isKindOfClass:[NSArray class]] && errors.count) {
            self.messageItem.title = errors[0][@"message"] ?: @"Unable to read headset status";
            self.messageItem.hidden = NO;
        }
    }
    NSString *message = value[@"error"] ?: value[@"message"];
    if ([message isKindOfClass:[NSString class]]) {
        self.messageItem.title = message;
        self.messageItem.hidden = NO;
    }
}
@end

void sonyctl_app_update(const char *json) {
    @autoreleasepool {
        NSData *data = [[NSString stringWithUTF8String:json] dataUsingEncoding:NSUTF8StringEncoding];
        NSDictionary *value = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
        if (![value isKindOfClass:[NSDictionary class]]) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (delegate) [delegate update:value];
            else pendingUpdate = value;
        });
    }
}

void sonyctl_app_run(void (*callback)(int)) {
    @autoreleasepool {
        actionCallback = callback;
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        delegate = [SonyCtlDelegate new];
        NSApp.delegate = delegate;
        [NSApp run];
        delegate = nil;
    }
}

void sonyctl_app_error(const char *message) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        [NSApp activateIgnoringOtherApps:YES];
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"sonyctl could not start";
        alert.informativeText = [NSString stringWithUTF8String:message];
        alert.alertStyle = NSAlertStyleWarning;
        [alert addButtonWithTitle:@"OK"];
        [alert runModal];
    }
}
