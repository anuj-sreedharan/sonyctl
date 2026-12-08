// SF Symbols used in the menu. Included only by macos.m.
#import <AppKit/AppKit.h>

// The first of `names` available on this macOS version (several need 13+).
static NSImage *symbol(NSArray<NSString *> *names) {
    for (NSString *name in names) {
        NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        if (image) return image;
    }
    return nil;
}

// macOS 27 hides symbol images in menus unless an item asks for them. The
// property is newer than the SDKs we build with, so set it by name.
static void set_icon(NSMenuItem *item, NSImage *image) {
    item.image = image;
    if ([item respondsToSelector:NSSelectorFromString(@"setPreferredImageVisibility:")])
        [item setValue:@1 forKey:@"preferredImageVisibility"]; // NSMenuItemImageVisibilityVisible
}

static NSImage *preset_icon(int preset) {
    switch (preset) {
        case 0x00: return symbol(@[@"circle.slash", @"nosign"]);
        case 0x20: return symbol(@[@"gamecontroller"]);
        case 0x30: return symbol(@[@"hifispeaker"]);
        case 0x31: return symbol(@[@"sparkles"]);
        case 0x32: return symbol(@[@"bolt"]);
        case 0x33: return symbol(@[@"leaf"]);
        default: return symbol(@[@"slider.vertical.3"]);
    }
}

static NSImage *battery_icon(NSNumber *percent) {
    int value = percent.intValue;
    if (!percent || value <= 10) return symbol(@[@"battery.0"]);
    if (value <= 35) return symbol(@[@"battery.25"]);
    if (value <= 60) return symbol(@[@"battery.50", @"battery.100"]);
    if (value <= 85) return symbol(@[@"battery.75", @"battery.100"]);
    return symbol(@[@"battery.100"]);
}

// `major` is the Bluetooth major device class.
static NSImage *device_icon(NSString *name, int major) {
    if ([name localizedCaseInsensitiveContainsString:@"iPad"]) return symbol(@[@"ipad"]);
    if (major == 1) return symbol(@[@"laptopcomputer"]);
    if (major == 2) return symbol(@[@"iphone"]);
    return symbol(@[@"hifispeaker"]);
}
