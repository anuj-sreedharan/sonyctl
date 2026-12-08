#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#include <stdlib.h>
#include <string.h>

// NSNumber must be constructed explicitly as BOOL: Objective-C comparisons
// and some IOBluetooth boolean types otherwise box as JSON integers.
static NSDictionary *device_record(NSString *address, NSString *name, BOOL connected, BOOL audio) {
    return @{
        @"address": [address stringByReplacingOccurrencesOfString:@"-" withString:@":"],
        @"name": name ?: @"Headset",
        @"connected": [NSNumber numberWithBool:connected],
        @"audio": [NSNumber numberWithBool:audio]
    };
}

// The caller owns the returned UTF-8 string and releases it with sonyctl_free.
char *sonyctl_devices(void) {
    @autoreleasepool {
        NSMutableArray *devices = [NSMutableArray array];
        for (IOBluetoothDevice *device in [IOBluetoothDevice pairedDevices]) {
            NSString *address = device.addressString;
            if (!address) continue;
            [devices addObject:device_record(address, device.name,
                                             [device isConnected], device.deviceClassMajor == 4)];
        }
        NSData *data = [NSJSONSerialization dataWithJSONObject:devices options:0 error:nil];
        if (!data) return NULL;
        NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return strdup(json.UTF8String);
    }
}

void sonyctl_free(char *value) { free(value); }

int sonyctl_connection(const char *address, int connect) {
    @autoreleasepool {
        NSString *mac = [NSString stringWithUTF8String:address];
        IOBluetoothDevice *device = [IOBluetoothDevice deviceWithAddressString:mac];
        if (!device || ![device isPaired]) return kIOReturnNotFound;
        if (connect) {
            if ([device isConnected]) return kIOReturnSuccess;
            // HCI page timeout is measured in 0.625 ms units (0x2000 = 5.12 s).
            return [device openConnection:nil withPageTimeout:0x2000 authenticationRequired:YES];
        }
        if (![device isConnected]) return kIOReturnSuccess;
        return [device closeConnection];
    }
}
