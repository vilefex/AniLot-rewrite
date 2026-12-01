// Точка входа iOS: готовим каталог данных и передаём управление Rust (GPUI).
#import <Foundation/Foundation.h>

extern void anilot_ios_main(void);

int main(int argc, char *argv[]) {
    @autoreleasepool {
        NSArray *dirs = NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES);
        NSString *dir = [dirs.firstObject stringByAppendingPathComponent:@"AniLot"];
        [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
        setenv("ANILOT_DATA_DIR", dir.UTF8String, 1);
        anilot_ios_main();
    }
    return 0;
}
