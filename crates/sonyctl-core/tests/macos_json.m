#import "../src/macos/bluetooth.m"

int main(void) {
    @autoreleasepool {
        NSArray *records = @[
            device_record(@"AA-BB-CC-DD-EE-FF", @"Headset", YES, YES),
            device_record(@"AA-BB-CC-DD-EE-00", nil, NO, NO)
        ];
        NSData *data = [NSJSONSerialization dataWithJSONObject:records options:0 error:nil];
        if (!data) return 1;
        fwrite(data.bytes, 1, data.length, stdout);
    }
    return 0;
}
