#import <AppKit/AppKit.h>
#import "macos_icons.h"

// Menu actions are sent to Rust as JSON; see `Action` in macos.rs.
static void (*actionCallback)(const char *);

static void send_action(NSDictionary *value) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:value options:0 error:nil];
    if (data) actionCallback([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding].UTF8String);
}

static NSTextField *caption(NSString *text, NSRect frame, NSView *parent) {
    NSTextField *label = [NSTextField labelWithString:text];
    label.frame = frame;
    label.font = [NSFont monospacedDigitSystemFontOfSize:10 weight:NSFontWeightRegular];
    label.textColor = NSColor.secondaryLabelColor;
    label.alignment = NSTextAlignmentCenter;
    [parent addSubview:label];
    return label;
}

@interface SonyCtlDelegate : NSObject <NSApplicationDelegate, NSMenuDelegate>
@property NSStatusItem *status;
@property NSMenuItem *nameItem;
@property NSMenuItem *connectionItem;
@property NSMenuItem *batteryItem;
@property NSMenuItem *messageItem;
@property NSMenuItem *connectItem;
@property NSMenuItem *disconnectItem;
// Noise control and equalizer; hidden until the headset reports its settings.
@property NSArray<NSMenuItem *> *soundItems;
@property NSArray<NSMenuItem *> *modeItems;
@property NSArray<NSMenuItem *> *ambientItems;
@property NSMenuItem *voiceItem;
@property NSMenuItem *autoItem;
@property NSSlider *levelSlider;
@property NSTextField *levelLabel;
@property NSMenuItem *eqItem;
@property NSTextField *eqHint;
@property NSArray<NSSlider *> *bandSliders;
@property NSArray<NSTextField *> *bandLabels;
@property NSMenuItem *dseeItem, *sidetoneItem;
@property NSMenuItem *codecItem;
@property NSMenuItem *sourceItem;
@property NSArray *builtDevices;
@property NSMenu *autoeqMenu;
@property NSArray *builtAutoeq;
@property NSArray *builtPresets;
@property NSDictionary *sound;
@property BOOL connected;
// A slider change that has not been sent yet; remote updates must not undo it.
@property BOOL editing;
// The custom preset whose bands are being dragged, fixed when dragging starts.
@property NSNumber *editedPreset;
@end

static SonyCtlDelegate *delegate;
static NSDictionary *pendingUpdate;

@implementation SonyCtlDelegate
- (NSMenuItem *)item:(NSString *)title icon:(NSArray *)icon action:(SEL)action menu:(NSMenu *)menu {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:action keyEquivalent:@""];
    item.target = action ? self : nil;
    item.enabled = action != nil;
    if (icon) set_icon(item, symbol(icon));
    [menu addItem:item];
    return item;
}
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.status = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    self.status.button.image = symbol(@[@"headphones"]);
    self.status.button.imagePosition = NSImageLeading;
    self.status.button.accessibilityLabel = @"Sony headset status";
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    menu.delegate = self;
    self.nameItem = [self item:@"Sony headset" icon:@[@"headphones"] action:nil menu:menu];
    self.connectionItem = [self item:@"Reading status…" icon:@[@"dot.radiowaves.left.and.right"] action:nil menu:menu];
    self.batteryItem = [self item:@"Battery: unknown" icon:@[@"battery.0"] action:nil menu:menu];
    self.messageItem = [self item:@"" icon:@[@"exclamationmark.triangle"] action:nil menu:menu];
    self.messageItem.hidden = YES;
    [self buildSound:menu];
    [menu addItem:[NSMenuItem separatorItem]];
    self.connectItem = [self item:@"Connect" icon:@[@"link"] action:@selector(connect:) menu:menu];
    self.disconnectItem = [self item:@"Disconnect" icon:@[@"xmark.circle"] action:@selector(disconnect:) menu:menu];
    self.connectItem.enabled = NO;
    self.disconnectItem.enabled = NO;
    [menu addItem:[NSMenuItem separatorItem]];
    [self item:@"Bluetooth Settings…" icon:@[@"gearshape"] action:@selector(settings:) menu:menu];
    NSMenuItem *quit = [[NSMenuItem alloc] initWithTitle:@"Quit sonyctl" action:@selector(terminate:) keyEquivalent:@"q"];
    set_icon(quit, symbol(@[@"power"]));
    quit.target = NSApp;
    [menu addItem:quit];
    self.status.menu = menu;
    [self showSound];
    if (pendingUpdate) { [self update:pendingUpdate]; pendingUpdate = nil; }
}
- (void)buildSound:(NSMenu *)menu {
    NSInteger first = menu.numberOfItems;
    self.codecItem = [self item:@"Codec" icon:@[@"waveform"] action:nil menu:menu];
    self.sourceItem = [self item:@"Playing From" icon:@[@"arrow.triangle.2.circlepath"] action:nil menu:menu];
    self.sourceItem.enabled = YES;
    self.sourceItem.submenu = [NSMenu new];
    self.sourceItem.submenu.autoenablesItems = NO;
    [menu addItem:[NSMenuItem separatorItem]];
    [self item:@"Noise Control" icon:nil action:nil menu:menu];
    NSMenuItem *nc = [self item:@"Noise Cancelling" icon:@[@"waveform.slash", @"waveform.path.badge.minus"] action:@selector(mode:) menu:menu];
    nc.representedObject = @"nc";
    NSMenuItem *ambient = [self item:@"Ambient Sound" icon:@[@"ear.and.waveform", @"ear"] action:@selector(mode:) menu:menu];
    ambient.representedObject = @"ambient";
    NSMenuItem *level = [self item:@"Ambient Level" icon:nil action:nil menu:menu];
    level.view = [self levelView];
    self.voiceItem = [self item:@"Focus on Voice" icon:@[@"person.wave.2"] action:@selector(voice:) menu:menu];
    self.autoItem = [self item:@"Auto Ambient Sound" icon:@[@"wand.and.stars"] action:@selector(autoAmbient:) menu:menu];
    self.voiceItem.indentationLevel = self.autoItem.indentationLevel = 1;
    NSMenuItem *off = [self item:@"Off" icon:@[@"circle.slash", @"nosign"] action:@selector(mode:) menu:menu];
    off.representedObject = @"off";
    self.modeItems = @[nc, ambient, off];
    self.ambientItems = @[level, self.voiceItem, self.autoItem];
    [menu addItem:[NSMenuItem separatorItem]];
    self.eqItem = [self item:@"Equalizer" icon:@[@"slider.vertical.3"] action:nil menu:menu];
    // Enable before nesting menus: AppKit leaves grandchildren disabled otherwise.
    self.eqItem.enabled = YES;
    self.eqItem.submenu = [NSMenu new];
    self.eqItem.submenu.autoenablesItems = NO;
    self.dseeItem = [self item:@"DSEE" icon:@[@"waveform.badge.plus", @"waveform.path.badge.plus"] action:@selector(toggle:) menu:menu];
    self.dseeItem.representedObject = @"dsee";
    self.sidetoneItem = [self item:@"Capture Voice During a Phone Call" icon:@[@"phone.and.waveform", @"phone"] action:@selector(toggle:) menu:menu];
    self.sidetoneItem.representedObject = @"sidetone";
    self.soundItems = [menu.itemArray subarrayWithRange:NSMakeRange(first, menu.numberOfItems - first)];
}
- (NSView *)levelView {
    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 250, 26)];
    view.autoresizingMask = NSViewWidthSizable;
    self.levelSlider = [NSSlider sliderWithValue:20 minValue:1 maxValue:20 target:self action:@selector(levelChanged:)];
    self.levelSlider.frame = NSMakeRect(44, 3, 168, 20);
    self.levelSlider.autoresizingMask = NSViewWidthSizable;
    self.levelSlider.accessibilityLabel = @"Ambient sound level";
    [view addSubview:self.levelSlider];
    self.levelLabel = caption(@"20", NSMakeRect(216, 6, 24, 14), view);
    self.levelLabel.autoresizingMask = NSViewMinXMargin;
    return view;
}

#pragma mark Settings and devices

- (NSDictionary *)showToggle:(NSMenuItem *)item {
    NSDictionary *value = self.sound[item.representedObject];
    item.hidden = ![value isKindOfClass:[NSDictionary class]];
    item.state = !item.hidden && [value[@"enabled"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    item.enabled = !item.hidden && [value[@"available"] boolValue];
    return item.hidden ? nil : value;
}
- (void)showSettings {
    [self showToggle:self.sidetoneItem];
    NSDictionary *dsee = [self showToggle:self.dseeItem];
    // The headset skips DSEE for some audio even when it is switched on.
    BOOL idle = [dsee[@"enabled"] boolValue] && ![dsee[@"active"] boolValue];
    if (dsee) self.dseeItem.title = idle ? [dsee[@"name"] stringByAppendingString:@" (not active)"] : dsee[@"name"];
}
- (void)toggle:(NSMenuItem *)sender { send_action(@{@"action": sender.representedObject, @"enabled": [NSNumber numberWithBool:sender.state == NSControlStateValueOff]}); }

// Connected devices only: the headset cannot play from the others.
- (void)showDevices {
    NSString *codec = self.sound[@"codec"];
    self.codecItem.hidden = ![codec isKindOfClass:[NSString class]];
    if (!self.codecItem.hidden) self.codecItem.title = [NSString stringWithFormat:@"Codec: %@", codec];
    NSArray<NSDictionary *> *devices = self.sound[@"devices"];
    self.sourceItem.hidden = !devices.count;
    if ([devices isEqual:self.builtDevices]) return;
    self.builtDevices = devices;
    self.sourceItem.title = @"Connected Devices";
    [self.sourceItem.submenu removeAllItems];
    for (NSDictionary *device in devices) {
        NSMenuItem *item = [self item:device[@"name"] icon:nil action:@selector(switchDevice:) menu:self.sourceItem.submenu];
        set_icon(item, device_icon(device[@"name"], [device[@"class"] intValue]));
        item.representedObject = device[@"address"];
        if (![device[@"playing"] boolValue]) continue;
        item.state = NSControlStateValueOn;
        self.sourceItem.title = [NSString stringWithFormat:@"Playing From: %@", device[@"name"]];
    }
}
- (void)switchDevice:(NSMenuItem *)sender {
    if (sender.state == NSControlStateValueOff) send_action(@{@"action": @"switch", @"address": sender.representedObject});
}

#pragma mark Equalizer

- (void)buildEqualizer:(NSDictionary *)eq {
    NSMenu *menu = self.eqItem.submenu;
    [menu removeAllItems];
    for (NSDictionary *preset in eq[@"presets"]) {
        NSMenuItem *item = [self item:preset[@"name"] icon:nil action:@selector(preset:) menu:menu];
        set_icon(item, preset_icon([preset[@"id"] intValue]));
        item.representedObject = preset[@"id"];
    }
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *autoeq = [self item:@"AutoEq" icon:@[@"waveform.path.ecg"] action:nil menu:menu];
    autoeq.enabled = YES;
    self.autoeqMenu = autoeq.submenu = [NSMenu new];
    self.autoeqMenu.autoenablesItems = NO;
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *bands = [self item:@"Bands" icon:nil action:nil menu:menu];
    bands.view = [self bandsView:eq];
    self.builtPresets = eq[@"presets"];
    self.builtAutoeq = nil;
}
- (NSView *)bandsView:(NSDictionary *)eq {
    NSArray<NSNumber *> *frequencies = eq[@"frequencies"];
    double limit = [eq[@"limit"] doubleValue];
    const CGFloat column = 32, margin = 14;
    CGFloat width = margin * 2 + column * frequencies.count;
    NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, width, 178)];
    NSMutableArray *sliders = [NSMutableArray array], *labels = [NSMutableArray array];
    for (NSUInteger i = 0; i < frequencies.count; i++) {
        int hz = frequencies[i].intValue;
        NSString *name = hz >= 1000 ? [NSString stringWithFormat:@"%gk", hz / 1000.0] : [NSString stringWithFormat:@"%d", hz];
        CGFloat x = margin + column * i;
        NSSlider *slider = [NSSlider sliderWithValue:0 minValue:-limit maxValue:limit target:self action:@selector(bandChanged:)];
        slider.vertical = YES;
        slider.frame = NSMakeRect(x + 5, 42, 22, 112);
        slider.accessibilityLabel = [NSString stringWithFormat:@"%d hertz", hz];
        [view addSubview:slider];
        [sliders addObject:slider];
        [labels addObject:caption(@"0", NSMakeRect(x, 158, column, 14), view)];
        caption(name, NSMakeRect(x, 26, column, 14), view);
    }
    self.eqHint = caption(@"", NSMakeRect(0, 6, width, 14), view);
    self.bandSliders = sliders;
    self.bandLabels = labels;
    return view;
}
- (void)labelBands {
    for (NSUInteger i = 0; i < self.bandSliders.count; i++) {
        long value = lround(self.bandSliders[i].doubleValue);
        self.bandLabels[i].stringValue = value ? [NSString stringWithFormat:@"%+ld", value] : @"0";
    }
}

#pragma mark AutoEq

// The custom preset that AutoEq curves are stored in.
- (NSNumber *)autoeqSlot {
    NSNumber *slot = [NSUserDefaults.standardUserDefaults objectForKey:@"autoeqSlot"];
    for (NSDictionary *preset in self.sound[@"eq"][@"presets"])
        if ([preset[@"custom"] boolValue] && [preset[@"id"] isEqual:slot]) return slot;
    return @0xa0;
}
- (NSString *)backupKey { return [NSString stringWithFormat:@"autoeqReplaced-%@", self.autoeqSlot]; }
- (NSArray<NSDictionary *> *)importedProfiles {
    return [NSUserDefaults.standardUserDefaults arrayForKey:@"autoeqImported"] ?: @[];
}
// The AutoEq profile with exactly these bands, if any.
- (NSDictionary *)profileFor:(NSArray *)bands {
    for (NSDictionary *profile in [self.sound[@"eq"][@"autoeq"] arrayByAddingObjectsFromArray:self.importedProfiles])
        if ([profile[@"bands"] isEqual:bands]) return profile;
    return nil;
}
- (void)buildAutoeq:(NSDictionary *)eq {
    // Rebuilding an open menu disrupts it, so only do so when something changed.
    BOOL restorable = [NSUserDefaults.standardUserDefaults arrayForKey:self.backupKey] != nil;
    NSArray *contents = @[eq, self.importedProfiles, self.autoeqSlot, @(restorable)];
    if ([contents isEqual:self.builtAutoeq]) return;
    self.builtAutoeq = contents;
    NSMenu *menu = self.autoeqMenu;
    [menu removeAllItems];
    NSDictionary *active = [eq[@"custom"] boolValue] ? [self profileFor:eq[@"bands"]] : nil;
    for (NSArray *group in @[eq[@"autoeq"], self.importedProfiles]) {
        for (NSDictionary *profile in group) {
            NSMenuItem *item = [self item:profile[@"name"] icon:@[group == eq[@"autoeq"] ? @"waveform.path.ecg" : @"doc.text"]
                                   action:@selector(applyProfile:) menu:menu];
            item.representedObject = profile[@"bands"];
            item.state = [profile isEqual:active] ? NSControlStateValueOn : NSControlStateValueOff;
        }
        if (group.count) [menu addItem:[NSMenuItem separatorItem]];
    }
    [self item:@"Import AutoEq File…" icon:@[@"square.and.arrow.down"] action:@selector(importProfile:) menu:menu];
    if (self.importedProfiles.count)
        [self item:@"Remove Imported Profiles" icon:@[@"trash"] action:@selector(removeImported:) menu:menu];
    [menu addItem:[NSMenuItem separatorItem]];
    [self item:@"Store In" icon:nil action:nil menu:menu];
    NSString *slotName = @"Custom";
    for (NSDictionary *preset in eq[@"presets"]) {
        if (![preset[@"custom"] boolValue]) continue;
        NSMenuItem *item = [self item:preset[@"name"] icon:@[@"slider.vertical.3"] action:@selector(chooseSlot:) menu:menu];
        item.representedObject = preset[@"id"];
        if ([preset[@"id"] isEqual:self.autoeqSlot]) { item.state = NSControlStateValueOn; slotName = preset[@"name"]; }
    }
    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *restore = [self item:[NSString stringWithFormat:@"Restore Previous %@ Curve", slotName]
                                icon:@[@"arrow.uturn.backward"] action:@selector(restoreCurve:) menu:menu];
    restore.enabled = restorable;
}
- (void)applyBands:(NSArray *)bands {
    send_action(@{@"action": @"replace", @"id": self.autoeqSlot, @"bands": bands});
}
- (void)applyProfile:(NSMenuItem *)sender { [self applyBands:sender.representedObject]; }
- (void)chooseSlot:(NSMenuItem *)sender {
    [NSUserDefaults.standardUserDefaults setObject:sender.representedObject forKey:@"autoeqSlot"];
    [self showSound];
}
- (void)restoreCurve:(id)sender {
    NSArray *bands = [NSUserDefaults.standardUserDefaults arrayForKey:self.backupKey];
    if (bands) send_action(@{@"action": @"bands", @"id": self.autoeqSlot, @"bands": bands});
}
- (void)importProfile:(id)sender {
    [NSApp activateIgnoringOtherApps:YES];
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.message = @"Choose an AutoEq FixedBandEQ.txt file";
    if ([panel runModal] == NSModalResponseOK) send_action(@{@"action": @"import", @"path": panel.URL.path});
}
- (void)removeImported:(id)sender {
    [NSUserDefaults.standardUserDefaults removeObjectForKey:@"autoeqImported"];
    [self showSound];
}
- (void)addImported:(NSDictionary *)profile {
    NSMutableArray *profiles = [self.importedProfiles mutableCopy];
    if (![profiles containsObject:profile]) [profiles addObject:profile];
    [NSUserDefaults.standardUserDefaults setObject:profiles forKey:@"autoeqImported"];
    [self applyBands:profile[@"bands"]];
}
// Remember the user's own curve; trying several profiles must not lose it.
- (void)backUp:(NSDictionary *)replaced {
    if ([self profileFor:replaced[@"bands"]]) return;
    [NSUserDefaults.standardUserDefaults setObject:replaced[@"bands"]
                                            forKey:[NSString stringWithFormat:@"autoeqReplaced-%@", replaced[@"id"]]];
}

#pragma mark Actions

// Send once the slider settles. Menus track in their own run-loop mode.
- (void)settle:(SEL)action {
    self.editing = YES;
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:action object:nil];
    [self performSelector:action withObject:nil afterDelay:0.25 inModes:@[NSRunLoopCommonModes]];
}
- (void)levelChanged:(id)sender {
    self.levelLabel.stringValue = [NSString stringWithFormat:@"%ld", lround(self.levelSlider.doubleValue)];
    [self settle:@selector(sendLevel)];
}
- (void)sendLevel {
    self.editing = NO;
    [self change:@{@"level": @(lround(self.levelSlider.doubleValue))}];
}
- (void)bandChanged:(id)sender {
    if (!self.editedPreset) self.editedPreset = self.sound[@"eq"][@"preset"];
    [self labelBands];
    [self settle:@selector(sendBands)];
}
- (void)sendBands {
    self.editing = NO;
    NSNumber *preset = self.editedPreset;
    self.editedPreset = nil;
    if (!preset) return;
    NSMutableArray *bands = [NSMutableArray array];
    for (NSSlider *slider in self.bandSliders) [bands addObject:@(lround(slider.doubleValue))];
    send_action(@{@"action": @"bands", @"id": preset, @"bands": bands});
}
// Send the current noise-control state with `changes` applied.
- (void)change:(NSDictionary *)changes {
    if (!self.sound) return;
    NSMutableDictionary *state = [self.sound mutableCopy];
    [state addEntriesFromDictionary:changes];
    self.sound = state;
    send_action(@{@"action": @"anc", @"mode": state[@"mode"], @"level": state[@"level"],
                  @"voice": state[@"voice"], @"auto": state[@"auto"]});
}
- (void)mode:(NSMenuItem *)sender { [self change:@{@"mode": sender.representedObject}]; }
- (void)voice:(NSMenuItem *)sender { [self change:@{@"voice": [NSNumber numberWithBool:sender.state == NSControlStateValueOff]}]; }
- (void)autoAmbient:(NSMenuItem *)sender { [self change:@{@"auto": [NSNumber numberWithBool:sender.state == NSControlStateValueOff]}]; }
- (void)preset:(NSMenuItem *)sender { send_action(@{@"action": @"preset", @"id": sender.representedObject}); }
- (void)connect:(id)sender { send_action(@{@"action": @"connect"}); }
- (void)disconnect:(id)sender { send_action(@{@"action": @"disconnect"}); }
- (void)settings:(id)sender {
    [[NSWorkspace sharedWorkspace] openURL:[NSURL URLWithString:@"x-apple.systempreferences:com.apple.Bluetooth"]];
}
// Pick up changes made on the headset or phone since the menu was last open.
- (void)menuWillOpen:(NSMenu *)menu {
    if (self.connected) send_action(@{@"action": @"refresh"});
}

#pragma mark Updates

- (void)showSound {
    NSDictionary *sound = self.connected ? self.sound : nil;
    if (sound && self.editing) return;
    for (NSMenuItem *item in self.soundItems) item.hidden = !sound;
    if (!sound) return;
    [self showSettings];
    [self showDevices];
    for (NSMenuItem *item in self.modeItems)
        item.state = [item.representedObject isEqual:sound[@"mode"]] ? NSControlStateValueOn : NSControlStateValueOff;
    BOOL ambient = [sound[@"mode"] isEqual:@"ambient"];
    for (NSMenuItem *item in self.ambientItems) item.hidden = !ambient;
    self.voiceItem.state = [sound[@"voice"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    self.autoItem.state = [sound[@"auto"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    self.levelSlider.doubleValue = [sound[@"level"] doubleValue];
    self.levelSlider.enabled = ![sound[@"auto"] boolValue];
    self.levelLabel.stringValue = [sound[@"level"] stringValue];

    NSDictionary *eq = sound[@"eq"];
    self.eqItem.hidden = ![eq isKindOfClass:[NSDictionary class]];
    if (self.eqItem.hidden) return;
    if (![eq[@"presets"] isEqual:self.builtPresets]) [self buildEqualizer:eq];
    [self buildAutoeq:eq];
    NSDictionary *profile = [eq[@"custom"] boolValue] ? [self profileFor:eq[@"bands"]] : nil;
    self.eqItem.title = profile ? [NSString stringWithFormat:@"Equalizer: %@ – %@", eq[@"name"], profile[@"name"]]
                                : [NSString stringWithFormat:@"Equalizer: %@", eq[@"name"]];
    for (NSMenuItem *item in self.eqItem.submenu.itemArray)
        item.state = [item.representedObject isEqual:eq[@"preset"]] ? NSControlStateValueOn : NSControlStateValueOff;
    BOOL custom = [eq[@"custom"] boolValue];
    for (NSUInteger i = 0; i < self.bandSliders.count; i++) {
        self.bandSliders[i].doubleValue = [eq[@"bands"][i] doubleValue];
        self.bandSliders[i].enabled = custom;
        self.bandSliders[i].alphaValue = custom ? 1 : 0.4;
    }
    [self labelBands];
    self.eqHint.stringValue = custom ? @"Hz" : @"Select a Custom preset to adjust bands";
}
- (void)showMessage:(NSString *)message {
    self.messageItem.title = message;
    self.messageItem.hidden = NO;
}
- (void)showSnapshot:(NSDictionary *)snapshot {
    NSString *name = snapshot[@"alias"];
    if (![name isKindOfClass:[NSString class]]) name = snapshot[@"name"];
    self.nameItem.title = [name isKindOfClass:[NSString class]] ? name : @"Sony headset";
    id connectedValue = snapshot[@"connected"];
    BOOL known = [connectedValue isKindOfClass:[NSNumber class]];
    self.connected = known && [connectedValue boolValue];
    self.connectionItem.title = known ? (self.connected ? @"Connected" : @"Disconnected") : @"Connection unknown";
    self.connectItem.enabled = known && !self.connected;
    self.disconnectItem.enabled = self.connected;
    NSDictionary *battery = snapshot[@"battery"];
    NSNumber *percent = [battery isKindOfClass:[NSDictionary class]] ? battery[@"percent"] : nil;
    self.batteryItem.title = percent ? [NSString stringWithFormat:@"Battery: %@%%", percent] : @"Battery: unavailable";
    set_icon(self.batteryItem, battery_icon(percent));
    self.status.button.title = percent ? [NSString stringWithFormat:@" %@%%", percent] : @"";
    self.status.button.appearsDisabled = !self.connected;
    self.status.button.toolTip = [NSString stringWithFormat:@"%@ — %@ — %@", self.nameItem.title, self.connectionItem.title, self.batteryItem.title];
    self.messageItem.hidden = YES;
    NSArray *errors = snapshot[@"errors"];
    if ([errors isKindOfClass:[NSArray class]] && errors.count)
        [self showMessage:errors[0][@"message"] ?: @"Unable to read headset status"];
    [self showSound];
}
- (void)update:(NSDictionary *)value {
    if (!self.status) { pendingUpdate = value; return; }
    if ([value[@"snapshot"] isKindOfClass:[NSDictionary class]]) [self showSnapshot:value[@"snapshot"]];
    if ([value[@"replaced"] isKindOfClass:[NSDictionary class]]) [self backUp:value[@"replaced"]];
    if (value[@"imported"]) [self addImported:value[@"imported"]];
    if (value[@"sound"]) {
        // Null means the headset could not be reached, so its settings are unknown.
        self.sound = [value[@"sound"] isKindOfClass:[NSDictionary class]] ? value[@"sound"] : nil;
        self.messageItem.hidden = YES;
        [self showSound];
    }
    NSString *message = value[@"error"] ?: value[@"message"] ?: value[@"soundError"];
    if ([message isKindOfClass:[NSString class]]) [self showMessage:message];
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

void sonyctl_app_run(void (*callback)(const char *)) {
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
