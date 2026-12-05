#import <Foundation/Foundation.h>
#include <stdio.h>
#include <string.h>

int titora_trash(const char *path, char *message, size_t capacity) {
    @autoreleasepool {
        NSFileManager *manager = NSFileManager.defaultManager;
        NSString *name = [manager stringWithFileSystemRepresentation:path length:strlen(path)];
        NSError *error = nil;
        if (name && [manager trashItemAtURL:[NSURL fileURLWithPath:name]
                            resultingItemURL:nil error:&error]) return 1;
        snprintf(message, capacity, "%s", error.localizedDescription.UTF8String ?: "无法移入废纸篓");
        return 0;
    }
}
