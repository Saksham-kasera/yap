// Native macOS Objective-C ARC bridge for Yap.
//
// Strict privacy & safety invariants:
// - Never logs raw audio, transcripts, LLM prompts, clipboard contents, file paths, or API keys.
// - Never captures screenshots.
// - Secrets live exclusively in macOS Keychain (kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly).
// - Password fields hard-blocked via IsSecureEventInputEnabled() AND AXSecureTextField.
// - All synthetic CGEvent inputs are tagged with YAP_SYNTHETIC_EVENT_TAG so our CGEventTap ignores them.
// - Native NSPanel Dynamic Island overlay uses zero WKWebView and never steals focus.

#import <Cocoa/Cocoa.h>
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AVFoundation/AVFoundation.h>
#import <Carbon/Carbon.h>
#import <Security/Security.h>
#import <QuartzCore/QuartzCore.h>
#include <malloc/malloc.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static const int64_t YAP_SYNTHETIC_EVENT_TAG = 0x59415001LL;
static const size_t YAP_MAX_PASTEBOARD_ENTRY_BYTES = 4 * 1024 * 1024;
static const size_t YAP_MAX_PASTEBOARD_TOTAL_BYTES = 8 * 1024 * 1024;

// Anti-deadlock main-thread dispatch helper.
static inline void yap_run_on_main_sync(dispatch_block_t block) {
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_sync(dispatch_get_main_queue(), block);
    }
}

static char *yap_dup_nsstring(NSString *str) {
    if (!str) {
        return NULL;
    }
    const char *utf8 = [str UTF8String];
    if (!utf8) {
        return NULL;
    }
    size_t len = strlen(utf8);
    char *copy = (char *)malloc(len + 1);
    if (!copy) {
        return NULL;
    }
    memcpy(copy, utf8, len + 1);
    return copy;
}

void yap_mac_free_cstr(char *ptr) {
    if (ptr) {
        free(ptr);
    }
}

static void yap_secure_zero(void *ptr, size_t len) {
    if (!ptr || len == 0) {
        return;
    }
    volatile uint8_t *p = (volatile uint8_t *)ptr;
    while (len--) {
        *p++ = 0;
    }
}

void yap_mac_free_zeroed(uint8_t *ptr, size_t len) {
    if (ptr) {
        yap_secure_zero(ptr, len);
        free(ptr);
    }
}

void yap_mac_trim_memory(void) {
    malloc_zone_pressure_relief(NULL, 0);
}

// ---------------------------------------------------------------------------
// Keychain (macOS Security.framework)
// ---------------------------------------------------------------------------

int32_t yap_mac_keychain_set(
    const char *service_utf8,
    const char *account_utf8,
    const uint8_t *value_ptr,
    size_t value_len
) {
    if (!service_utf8 || !account_utf8 || (!value_ptr && value_len > 0)) {
        return -50; // errSecParam
    }
    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:service_utf8];
        NSString *account = [NSString stringWithUTF8String:account_utf8];
        if (!service || !account) {
            return -50;
        }
        NSMutableData *secretData = [NSMutableData dataWithBytes:value_ptr length:value_len];

        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
        };

        OSStatus exists = SecItemCopyMatching((__bridge CFDictionaryRef)query, NULL);
        OSStatus status;
        if (exists == errSecSuccess) {
            NSDictionary *attrs = @{
                (__bridge id)kSecValueData: secretData,
                (__bridge id)kSecAttrAccessible: (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            };
            status = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)attrs);
        } else {
            NSMutableDictionary *addItem = [query mutableCopy];
            addItem[(__bridge id)kSecValueData] = secretData;
            addItem[(__bridge id)kSecAttrAccessible] = (__bridge id)kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
            status = SecItemAdd((__bridge CFDictionaryRef)addItem, NULL);
        }

        if (secretData.length > 0) {
            yap_secure_zero(secretData.mutableBytes, secretData.length);
        }
        return (int32_t)status;
    }
}

// Returns: 0 = found, 1 = not found, < 0 = OSStatus error
int32_t yap_mac_keychain_get(
    const char *service_utf8,
    const char *account_utf8,
    uint8_t **out_buf,
    size_t *out_len
) {
    if (!service_utf8 || !account_utf8 || !out_buf || !out_len) {
        return -50;
    }
    *out_buf = NULL;
    *out_len = 0;

    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:service_utf8];
        NSString *account = [NSString stringWithUTF8String:account_utf8];
        if (!service || !account) {
            return -50;
        }

        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
            (__bridge id)kSecReturnData: @YES,
            (__bridge id)kSecMatchLimit: (__bridge id)kSecMatchLimitOne,
        };

        CFTypeRef result = NULL;
        OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        if (status == errSecItemNotFound) {
            return 1;
        }
        if (status != errSecSuccess || !result) {
            if (result) {
                CFRelease(result);
            }
            return status < 0 ? (int32_t)status : -1;
        }

        NSData *data = (__bridge_transfer NSData *)result;
        size_t len = data.length;
        uint8_t *copy = (uint8_t *)malloc(len > 0 ? len : 1);
        if (!copy) {
            return -108; // errSecAllocate
        }
        if (len > 0) {
            memcpy(copy, data.bytes, len);
        }
        *out_buf = copy;
        *out_len = len;
        return 0;
    }
}

int32_t yap_mac_keychain_delete(const char *service_utf8, const char *account_utf8) {
    if (!service_utf8 || !account_utf8) {
        return -50;
    }
    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:service_utf8];
        NSString *account = [NSString stringWithUTF8String:account_utf8];
        if (!service || !account) {
            return -50;
        }
        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
        };
        OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
        if (status == errSecItemNotFound) {
            return 0;
        }
        return (int32_t)status;
    }
}

// ---------------------------------------------------------------------------
// Permissions & System Settings links
// ---------------------------------------------------------------------------

// out_microphone: 0 = not_determined, 1 = denied/restricted, 2 = authorized, -1 = unknown
void yap_mac_check_permissions(
    bool *out_accessibility,
    bool *out_input_monitoring,
    int32_t *out_microphone
) {
    if (out_accessibility) {
        *out_accessibility = AXIsProcessTrusted() ? true : false;
    }
    if (out_input_monitoring) {
        if (@available(macOS 10.15, *)) {
            *out_input_monitoring = CGPreflightListenEventAccess() ? true : false;
        } else {
            *out_input_monitoring = true;
        }
    }
    if (out_microphone) {
        AVAuthorizationStatus auth = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        switch (auth) {
            case AVAuthorizationStatusNotDetermined:
                *out_microphone = 0;
                break;
            case AVAuthorizationStatusRestricted:
            case AVAuthorizationStatusDenied:
                *out_microphone = 1;
                break;
            case AVAuthorizationStatusAuthorized:
                *out_microphone = 2;
                break;
            default:
                *out_microphone = -1;
                break;
        }
    }
}

void yap_mac_request_accessibility(void) {
    NSDictionary *opts = @{ (__bridge id)kAXTrustedCheckOptionPrompt: @YES };
    AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
}

bool yap_mac_request_input_monitoring(void) {
    if (@available(macOS 10.15, *)) {
        return CGRequestListenEventAccess() ? true : false;
    }
    return true;
}

bool yap_mac_open_url(const char *url_utf8) {
    if (!url_utf8) {
        return false;
    }
    @autoreleasepool {
        NSString *str = [NSString stringWithUTF8String:url_utf8];
        if (!str) {
            return false;
        }
        NSURL *url = [NSURL URLWithString:str];
        if (!url) {
            return false;
        }
        return [[NSWorkspace sharedWorkspace] openURL:url] ? true : false;
    }
}

// ---------------------------------------------------------------------------
// Global Keyboard Hook (CGEventTap on dedicated CFRunLoop thread)
// ---------------------------------------------------------------------------

typedef void (*YapMacKeyCallback)(uint16_t keycode, bool is_down, uint32_t timestamp_ms, void *user_data);

typedef struct {
    YapMacKeyCallback callback;
    void *user_data;
    CFMachPortRef tap;
    CFRunLoopSourceRef source;
    CFRunLoopRef run_loop;
    pthread_t thread;
    pthread_mutex_t ready_mu;
    pthread_cond_t ready_cv;
    bool ready;
    bool started;
    bool stop_requested;
    CGEventFlags last_flags;
} YapMacHookCtx;

typedef struct {
    uint16_t keycode;
    uint64_t mask;
} YapModifierMaskEntry;

static const YapModifierMaskEntry YAP_MOD_MASKS[] = {
    { 0x37, NX_DEVICELCMDKEYMASK },   // Left Command
    { 0x36, NX_DEVICERCMDKEYMASK },   // Right Command
    { 0x3A, NX_DEVICELALTKEYMASK },   // Left Option
    { 0x3D, NX_DEVICERALTKEYMASK },   // Right Option
    { 0x38, NX_DEVICELSHIFTKEYMASK }, // Left Shift
    { 0x3C, NX_DEVICERSHIFTKEYMASK }, // Right Shift
    { 0x3B, NX_DEVICELCTLKEYMASK },   // Left Control
    { 0x3E, NX_DEVICERCTLKEYMASK },   // Right Control
};

static uint32_t yap_event_timestamp_ms(CGEventRef event) {
    CGEventTimestamp ns = CGEventGetTimestamp(event);
    return (uint32_t)(ns / 1000000ULL);
}

static CGEventRef yap_event_tap_cb(
    CGEventTapProxy proxy,
    CGEventType type,
    CGEventRef event,
    void *user_info
) {
    (void)proxy;
    YapMacHookCtx *ctx = (YapMacHookCtx *)user_info;
    if (!ctx || ctx->stop_requested) {
        return event;
    }

    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (ctx->tap && !ctx->stop_requested) {
            CGEventTapEnable(ctx->tap, true);
        }
        return event;
    }

    if (CGEventGetIntegerValueField(event, kCGEventSourceUserData) == YAP_SYNTHETIC_EVENT_TAG) {
        return event;
    }

    uint32_t ts_ms = yap_event_timestamp_ms(event);
    if (type == kCGEventKeyDown || type == kCGEventKeyUp) {
        // Ignore autorepeat key-down events so hold/double-tap state machines stay clean.
        if (type == kCGEventKeyDown &&
            CGEventGetIntegerValueField(event, kCGKeyboardEventAutorepeat) != 0) {
            return event;
        }
        uint16_t keycode = (uint16_t)CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode);
        bool is_down = (type == kCGEventKeyDown);
        ctx->callback(keycode, is_down, ts_ms, ctx->user_data);
    } else if (type == kCGEventFlagsChanged) {
        uint16_t keycode = (uint16_t)CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode);
        CGEventFlags flags = CGEventGetFlags(event);
        bool handled = false;
        size_t count = sizeof(YAP_MOD_MASKS) / sizeof(YAP_MOD_MASKS[0]);
        for (size_t i = 0; i < count; i++) {
            if (YAP_MOD_MASKS[i].keycode == keycode) {
                bool is_down = (flags & YAP_MOD_MASKS[i].mask) != 0;
                bool was_down = (ctx->last_flags & YAP_MOD_MASKS[i].mask) != 0;
                if (is_down != was_down) {
                    ctx->callback(keycode, is_down, ts_ms, ctx->user_data);
                }
                handled = true;
                break;
            }
        }
        if (!handled) {
            // Fallback for Caps Lock (0x39) or Fn (0x3F) if ever configured.
            if (keycode == 0x39) {
                bool is_down = (flags & kCGEventFlagMaskAlphaShift) != 0;
                ctx->callback(keycode, is_down, ts_ms, ctx->user_data);
            } else if (keycode == 0x3F) {
                bool is_down = (flags & kCGEventFlagMaskSecondaryFn) != 0;
                ctx->callback(keycode, is_down, ts_ms, ctx->user_data);
            }
        }
        ctx->last_flags = flags;
    }

    return event;
}

static void *yap_hook_thread_main(void *arg) {
    YapMacHookCtx *ctx = (YapMacHookCtx *)arg;
    CGEventMask mask = CGEventMaskBit(kCGEventKeyDown) |
                       CGEventMaskBit(kCGEventKeyUp) |
                       CGEventMaskBit(kCGEventFlagsChanged);

    ctx->last_flags = CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState);
    CFMachPortRef tap = CGEventTapCreate(
        kCGSessionEventTap,
        kCGHeadInsertEventTap,
        kCGEventTapOptionListenOnly,
        mask,
        yap_event_tap_cb,
        ctx
    );
    if (!tap) {
        pthread_mutex_lock(&ctx->ready_mu);
        ctx->started = false;
        ctx->ready = true;
        pthread_cond_signal(&ctx->ready_cv);
        pthread_mutex_unlock(&ctx->ready_mu);
        return NULL;
    }

    CFRunLoopSourceRef source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0);
    if (!source) {
        CFMachPortInvalidate(tap);
        CFRelease(tap);
        pthread_mutex_lock(&ctx->ready_mu);
        ctx->started = false;
        ctx->ready = true;
        pthread_cond_signal(&ctx->ready_cv);
        pthread_mutex_unlock(&ctx->ready_mu);
        return NULL;
    }

    CFRunLoopRef rl = CFRunLoopGetCurrent();
    CFRetain(rl);
    ctx->tap = tap;
    ctx->source = source;
    ctx->run_loop = rl;

    CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
    CGEventTapEnable(tap, true);

    pthread_mutex_lock(&ctx->ready_mu);
    ctx->started = true;
    ctx->ready = true;
    pthread_cond_signal(&ctx->ready_cv);
    pthread_mutex_unlock(&ctx->ready_mu);

    CFRunLoopRun();

    CGEventTapEnable(tap, false);
    CFRunLoopRemoveSource(rl, source, kCFRunLoopCommonModes);
    CFMachPortInvalidate(tap);
    CFRelease(source);
    CFRelease(tap);
    CFRelease(rl);
    ctx->source = NULL;
    ctx->tap = NULL;
    ctx->run_loop = NULL;
    return NULL;
}

void *yap_mac_hook_start(YapMacKeyCallback callback, void *user_data) {
    if (!callback) {
        return NULL;
    }
    YapMacHookCtx *ctx = (YapMacHookCtx *)calloc(1, sizeof(YapMacHookCtx));
    if (!ctx) {
        return NULL;
    }
    ctx->callback = callback;
    ctx->user_data = user_data;
    pthread_mutex_init(&ctx->ready_mu, NULL);
    pthread_cond_init(&ctx->ready_cv, NULL);
    ctx->ready = false;

    if (pthread_create(&ctx->thread, NULL, yap_hook_thread_main, ctx) != 0) {
        pthread_cond_destroy(&ctx->ready_cv);
        pthread_mutex_destroy(&ctx->ready_mu);
        free(ctx);
        return NULL;
    }
    pthread_mutex_lock(&ctx->ready_mu);
    while (!ctx->ready) {
        pthread_cond_wait(&ctx->ready_cv, &ctx->ready_mu);
    }
    bool started = ctx->started;
    pthread_mutex_unlock(&ctx->ready_mu);
    if (!started) {
        pthread_join(ctx->thread, NULL);
        pthread_cond_destroy(&ctx->ready_cv);
        pthread_mutex_destroy(&ctx->ready_mu);
        free(ctx);
        return NULL;
    }
    return ctx;
}

void yap_mac_hook_stop(void *handle) {
    if (!handle) {
        return;
    }
    YapMacHookCtx *ctx = (YapMacHookCtx *)handle;
    ctx->stop_requested = true;
    if (ctx->run_loop) {
        CFRunLoopStop(ctx->run_loop);
    }
    pthread_join(ctx->thread, NULL);
    pthread_cond_destroy(&ctx->ready_cv);
    pthread_mutex_destroy(&ctx->ready_mu);
    free(ctx);
}

// ---------------------------------------------------------------------------
// Foreground App, Password-Field Hard Block, & Accessibility Probe
// ---------------------------------------------------------------------------

static CFTypeRef yap_ax_copy_attr(AXUIElementRef elem, CFStringRef attr) {
    if (!elem || !attr) {
        return NULL;
    }
    CFTypeRef val = NULL;
    if (AXUIElementCopyAttributeValue(elem, attr, &val) != kAXErrorSuccess) {
        return NULL;
    }
    return val;
}

static bool yap_ax_is_secure_element(AXUIElementRef elem) {
    if (!elem) {
        return false;
    }
    CFTypeRef subrole = yap_ax_copy_attr(elem, kAXSubroleAttribute);
    bool secure = false;
    if (subrole && CFGetTypeID(subrole) == CFStringGetTypeID()) {
        secure = CFStringCompare((CFStringRef)subrole, kAXSecureTextFieldSubrole, 0) == kCFCompareEqualTo;
    }
    if (subrole) {
        CFRelease(subrole);
    }
    return secure;
}

bool yap_mac_is_secure_input_or_password(int32_t pid) {
    if (IsSecureEventInputEnabled()) {
        return true;
    }
    if (!AXIsProcessTrusted()) {
        return false;
    }
    if (pid <= 0) {
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        pid = front ? (int32_t)front.processIdentifier : 0;
    }
    if (pid <= 0) {
        return false;
    }

    AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
    if (!app) {
        return false;
    }
    AXUIElementSetMessagingTimeout(app, 0.25f);
    CFTypeRef focused = yap_ax_copy_attr(app, kAXFocusedUIElementAttribute);
    bool is_password = false;
    if (focused && CFGetTypeID(focused) == AXUIElementGetTypeID()) {
        is_password = yap_ax_is_secure_element((AXUIElementRef)focused);
    }
    if (focused) {
        CFRelease(focused);
    }
    CFRelease(app);
    return is_password;
}

bool yap_mac_foreground_app(int32_t *out_pid, char *out_name_buf, size_t out_name_cap) {
    @autoreleasepool {
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        if (!front) {
            return false;
        }
        if (out_pid) {
            *out_pid = (int32_t)front.processIdentifier;
        }
        if (out_name_buf && out_name_cap > 0) {
            NSString *name = front.localizedName ?: @"";
            const char *utf8 = [name UTF8String] ?: "";
            strncpy(out_name_buf, utf8, out_name_cap - 1);
            out_name_buf[out_name_cap - 1] = '\0';
        }
        return true;
    }
}

void yap_mac_probe_ax_session(
    int32_t pid,
    bool capture_selection,
    bool capture_context,
    bool *out_is_password,
    char **out_selected,
    char **out_app,
    char **out_window,
    char **out_control,
    char **out_role
) {
    if (out_is_password) *out_is_password = false;
    if (out_selected) *out_selected = NULL;
    if (out_app) *out_app = NULL;
    if (out_window) *out_window = NULL;
    if (out_control) *out_control = NULL;
    if (out_role) *out_role = NULL;

    if (IsSecureEventInputEnabled()) {
        if (out_is_password) *out_is_password = true;
        return;
    }
    if (!AXIsProcessTrusted() || pid <= 0) {
        return;
    }

    @autoreleasepool {
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        if (!app) {
            return;
        }
        AXUIElementSetMessagingTimeout(app, 0.25f);

        CFTypeRef focused_ref = yap_ax_copy_attr(app, kAXFocusedUIElementAttribute);
        if (focused_ref && CFGetTypeID(focused_ref) == AXUIElementGetTypeID()) {
            AXUIElementRef focused = (AXUIElementRef)focused_ref;
            if (yap_ax_is_secure_element(focused)) {
                if (out_is_password) *out_is_password = true;
                CFRelease(focused_ref);
                CFRelease(app);
                return;
            }

            if (capture_selection && out_selected) {
                CFTypeRef sel_ref = yap_ax_copy_attr(focused, kAXSelectedTextAttribute);
                if (sel_ref && CFGetTypeID(sel_ref) == CFStringGetTypeID()) {
                    *out_selected = yap_dup_nsstring((__bridge NSString *)sel_ref);
                }
                if (sel_ref) CFRelease(sel_ref);
            }

            if (capture_context) {
                if (out_app) {
                    NSRunningApplication *ra = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
                    if (ra && ra.localizedName) {
                        *out_app = yap_dup_nsstring(ra.localizedName);
                    }
                }
                if (out_window) {
                    CFTypeRef win_ref = yap_ax_copy_attr(app, kAXFocusedWindowAttribute);
                    if (win_ref && CFGetTypeID(win_ref) == AXUIElementGetTypeID()) {
                        CFTypeRef title_ref = yap_ax_copy_attr((AXUIElementRef)win_ref, kAXTitleAttribute);
                        if (title_ref && CFGetTypeID(title_ref) == CFStringGetTypeID()) {
                            *out_window = yap_dup_nsstring((__bridge NSString *)title_ref);
                        }
                        if (title_ref) CFRelease(title_ref);
                    }
                    if (win_ref) CFRelease(win_ref);
                }
                if (out_control) {
                    CFTypeRef desc_ref = yap_ax_copy_attr(focused, kAXDescriptionAttribute);
                    if (!desc_ref) {
                        desc_ref = yap_ax_copy_attr(focused, kAXTitleAttribute);
                    }
                    if (desc_ref && CFGetTypeID(desc_ref) == CFStringGetTypeID()) {
                        *out_control = yap_dup_nsstring((__bridge NSString *)desc_ref);
                    }
                    if (desc_ref) CFRelease(desc_ref);
                }
                if (out_role) {
                    CFTypeRef role_ref = yap_ax_copy_attr(focused, kAXRoleAttribute);
                    if (role_ref && CFGetTypeID(role_ref) == CFStringGetTypeID()) {
                        *out_role = yap_dup_nsstring((__bridge NSString *)role_ref);
                    }
                    if (role_ref) CFRelease(role_ref);
                }
            }
        }
        if (focused_ref) CFRelease(focused_ref);
        CFRelease(app);
    }
}

// ---------------------------------------------------------------------------
// Clipboard (NSPasteboard) & Synthetic Input (CGEventPost)
// ---------------------------------------------------------------------------

int64_t yap_mac_pasteboard_change_count(void) {
    @autoreleasepool {
        return (int64_t)[[NSPasteboard generalPasteboard] changeCount];
    }
}

void *yap_mac_pasteboard_snapshot(size_t *out_count) {
    if (out_count) *out_count = 0;
    @autoreleasepool {
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        NSMutableArray<NSDictionary<NSString *, NSData *> *> *saved = [NSMutableArray array];
        size_t total_bytes = 0;

        for (NSPasteboardItem *item in pb.pasteboardItems) {
            NSMutableDictionary<NSString *, NSData *> *entry = [NSMutableDictionary dictionary];
            for (NSPasteboardType type in item.types) {
                NSData *data = [item dataForType:type];
                if (!data) continue;
                size_t len = data.length;
                if (len > YAP_MAX_PASTEBOARD_ENTRY_BYTES) continue;
                if (total_bytes + len > YAP_MAX_PASTEBOARD_TOTAL_BYTES) break;
                entry[type] = [NSMutableData dataWithData:data];
                total_bytes += len;
            }
            if (entry.count > 0) {
                [saved addObject:entry];
            }
        }

        if (out_count) *out_count = saved.count;
        return (__bridge_retained void *)saved;
    }
}

void yap_mac_pasteboard_snapshot_free(void *snapshot_ptr) {
    if (!snapshot_ptr) return;
    @autoreleasepool {
        NSMutableArray<NSDictionary<NSString *, NSData *> *> *saved =
            (__bridge_transfer NSMutableArray<NSDictionary<NSString *, NSData *> *> *)snapshot_ptr;
        for (NSDictionary<NSString *, NSData *> *entry in saved) {
            for (NSData *val in entry.allValues) {
                if ([val isKindOfClass:[NSMutableData class]] && val.length > 0) {
                    NSMutableData *mdata = (NSMutableData *)val;
                    yap_secure_zero(mdata.mutableBytes, mdata.length);
                }
            }
        }
        [saved removeAllObjects];
    }
}

void yap_mac_pasteboard_restore(void *snapshot_ptr, int64_t expected_change_count) {
    @autoreleasepool {
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        if ((int64_t)pb.changeCount != expected_change_count) {
            return;
        }
        [pb clearContents];
        if (!snapshot_ptr) {
            return;
        }
        NSArray<NSDictionary<NSString *, NSData *> *> *saved =
            (__bridge NSArray<NSDictionary<NSString *, NSData *> *> *)snapshot_ptr;
        if (saved.count == 0) {
            return;
        }
        NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray arrayWithCapacity:saved.count];
        for (NSDictionary<NSString *, NSData *> *entry in saved) {
            NSPasteboardItem *pbItem = [[NSPasteboardItem alloc] init];
            for (NSString *type in entry) {
                [pbItem setData:entry[type] forType:type];
            }
            [items addObject:pbItem];
        }
        [pb writeObjects:items];
    }
}

int64_t yap_mac_pasteboard_write_utf8(const char *text_utf8, bool mark_transient) {
    @autoreleasepool {
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        NSString *text = text_utf8 ? [NSString stringWithUTF8String:text_utf8] : @"";
        if (!text) text = @"";
        [pb setString:text forType:NSPasteboardTypeString];
        if (mark_transient) {
            NSData *empty = [NSData data];
            [pb setData:empty forType:@"org.nspasteboard.TransientType"];
            [pb setData:empty forType:@"org.nspasteboard.ConcealedType"];
        }
        return (int64_t)pb.changeCount;
    }
}

char *yap_mac_pasteboard_read_utf8(void) {
    @autoreleasepool {
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        NSString *str = [pb stringForType:NSPasteboardTypeString];
        return yap_dup_nsstring(str);
    }
}

bool yap_mac_any_modifier_down(void) {
    CGEventFlags flags = CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState);
    CGEventFlags mask = kCGEventFlagMaskCommand |
                        kCGEventFlagMaskAlternate |
                        kCGEventFlagMaskControl |
                        kCGEventFlagMaskShift;
    return (flags & mask) != 0;
}

bool yap_mac_post_key_chord(uint16_t keycode, bool cmd) {
    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    CGEventRef down = CGEventCreateKeyboardEvent(src, (CGKeyCode)keycode, true);
    CGEventRef up = CGEventCreateKeyboardEvent(src, (CGKeyCode)keycode, false);
    if (src) CFRelease(src);
    if (!down || !up) {
        if (down) CFRelease(down);
        if (up) CFRelease(up);
        return false;
    }

    CGEventSetIntegerValueField(down, kCGEventSourceUserData, YAP_SYNTHETIC_EVENT_TAG);
    CGEventSetIntegerValueField(up, kCGEventSourceUserData, YAP_SYNTHETIC_EVENT_TAG);
    if (cmd) {
        CGEventSetFlags(down, kCGEventFlagMaskCommand);
        CGEventSetFlags(up, kCGEventFlagMaskCommand);
    } else {
        CGEventSetFlags(down, 0);
        CGEventSetFlags(up, 0);
    }

    CGEventPost(kCGHIDEventTap, down);
    CGEventPost(kCGHIDEventTap, up);
    CFRelease(down);
    CFRelease(up);
    return true;
}

bool yap_mac_type_unicode_utf16(const uint16_t *units, size_t len) {
    if (!units || len == 0) {
        return true;
    }
    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
    size_t i = 0;
    while (i < len) {
        if (units[i] == '\r' || units[i] == '\n') {
            if (units[i] == '\r' && i + 1 < len && units[i + 1] == '\n') {
                i += 2;
            } else {
                i += 1;
            }
            if (!yap_mac_post_key_chord(0x24 /* kVK_Return */, false)) {
                if (src) CFRelease(src);
                return false;
            }
            continue;
        }

        size_t chunk_end = i;
        while (chunk_end < len && chunk_end - i < 20 &&
               units[chunk_end] != '\r' && units[chunk_end] != '\n') {
            chunk_end++;
        }
        UniCharCount count = (UniCharCount)(chunk_end - i);
        CGEventRef down = CGEventCreateKeyboardEvent(src, 0, true);
        CGEventRef up = CGEventCreateKeyboardEvent(src, 0, false);
        if (!down || !up) {
            if (down) CFRelease(down);
            if (up) CFRelease(up);
            if (src) CFRelease(src);
            return false;
        }
        CGEventSetIntegerValueField(down, kCGEventSourceUserData, YAP_SYNTHETIC_EVENT_TAG);
        CGEventSetIntegerValueField(up, kCGEventSourceUserData, YAP_SYNTHETIC_EVENT_TAG);
        CGEventKeyboardSetUnicodeString(down, count, (const UniChar *)(units + i));
        CGEventKeyboardSetUnicodeString(up, count, (const UniChar *)(units + i));
        CGEventPost(kCGHIDEventTap, down);
        CGEventPost(kCGHIDEventTap, up);
        CFRelease(down);
        CFRelease(up);
        i = chunk_end;
    }
    if (src) CFRelease(src);
    return true;
}

// ---------------------------------------------------------------------------
// Running Apps & Activation (NSWorkspace)
// ---------------------------------------------------------------------------

typedef void (*YapMacAppEnumCallback)(int32_t pid, const char *name_utf8, void *user_data);

void yap_mac_list_running_apps(YapMacAppEnumCallback callback, void *user_data) {
    if (!callback) return;
    @autoreleasepool {
        pid_t self_pid = [[NSProcessInfo processInfo] processIdentifier];
        NSArray<NSRunningApplication *> *apps = [[NSWorkspace sharedWorkspace] runningApplications];
        for (NSRunningApplication *app in apps) {
            if (app.processIdentifier == self_pid || app.terminated) continue;
            if (app.activationPolicy != NSApplicationActivationPolicyRegular) continue;
            NSString *name = app.localizedName ?: @"";
            if (name.length == 0) continue;
            const char *utf8 = [name UTF8String];
            if (utf8) {
                callback((int32_t)app.processIdentifier, utf8, user_data);
            }
        }
    }
}

bool yap_mac_activate_pid(int32_t pid) {
    if (pid <= 0) return false;
    @autoreleasepool {
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
        if (!app || app.terminated) {
            return false;
        }
        [app unhide];
        return [app activateWithOptions:NSApplicationActivateIgnoringOtherApps] ? true : false;
    }
}

// ---------------------------------------------------------------------------
// Power Sleep / Wake Notifications
// ---------------------------------------------------------------------------

typedef void (*YapMacPowerCallback)(bool suspending, void *user_data);

@interface YapMacPowerCtx : NSObject
@property (nonatomic, strong) id sleepObserver;
@property (nonatomic, strong) id wakeObserver;
@end

@implementation YapMacPowerCtx
@end

void *yap_mac_power_start(YapMacPowerCallback callback, void *user_data) {
    if (!callback) return NULL;
    @autoreleasepool {
        NSNotificationCenter *nc = [[NSWorkspace sharedWorkspace] notificationCenter];
        id sleep_obs = [nc addObserverForName:NSWorkspaceWillSleepNotification
                                       object:nil
                                        queue:nil
                                   usingBlock:^(NSNotification *note) {
                                       (void)note;
                                       callback(true, user_data);
                                   }];
        id wake_obs = [nc addObserverForName:NSWorkspaceDidWakeNotification
                                      object:nil
                                       queue:nil
                                  usingBlock:^(NSNotification *note) {
                                      (void)note;
                                      callback(false, user_data);
                                  }];
        YapMacPowerCtx *ctx = [[YapMacPowerCtx alloc] init];
        ctx.sleepObserver = sleep_obs;
        ctx.wakeObserver = wake_obs;
        return (__bridge_retained void *)ctx;
    }
}

void yap_mac_power_stop(void *handle) {
    if (!handle) return;
    @autoreleasepool {
        YapMacPowerCtx *ctx = (__bridge_transfer YapMacPowerCtx *)handle;
        NSNotificationCenter *nc = [[NSWorkspace sharedWorkspace] notificationCenter];
        if (ctx.sleepObserver) [nc removeObserver:ctx.sleepObserver];
        if (ctx.wakeObserver) [nc removeObserver:ctx.wakeObserver];
        ctx.sleepObserver = nil;
        ctx.wakeObserver = nil;
    }
}

// ---------------------------------------------------------------------------
// CoreText SF Pro Text Rasterization (8-bit grayscale coverage mask)
// ---------------------------------------------------------------------------

static CTFontRef yap_create_ui_font(CGFloat font_px) {
    CTFontRef base = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, font_px, NULL);
    if (!base) {
        return CTFontCreateWithName(CFSTR("Helvetica Neue"), font_px, NULL);
    }
    CTFontDescriptorRef base_desc = CTFontCopyFontDescriptor(base);
    // Apply Semibold weight + tabular numerals so live timers never jitter horizontally.
    NSDictionary *traits = @{ (__bridge id)kCTFontWeightTrait: @(0.23) }; // ~Semibold
    NSArray *features = @[
        @{
            (__bridge id)kCTFontFeatureTypeIdentifierKey: @(kNumberSpacingType),
            (__bridge id)kCTFontFeatureSelectorIdentifierKey: @(kMonospacedNumbersSelector),
        }
    ];
    NSDictionary *attrs = @{
        (__bridge id)kCTFontTraitsAttribute: traits,
        (__bridge id)kCTFontFeatureSettingsAttribute: features,
    };
    CTFontDescriptorRef styled_desc = CTFontDescriptorCreateCopyWithAttributes(
        base_desc,
        (__bridge CFDictionaryRef)attrs
    );
    CFRelease(base_desc);
    CTFontRef styled = CTFontCreateWithFontDescriptor(styled_desc, font_px, NULL);
    CFRelease(styled_desc);
    if (styled) {
        CFRelease(base);
        return styled;
    }
    return base;
}

bool yap_mac_rasterize_text_mask(
    const char *text_utf8,
    float font_px,
    uint32_t *out_w,
    uint32_t *out_h,
    uint8_t **out_buf
) {
    if (!text_utf8 || !out_w || !out_h || !out_buf || font_px <= 1.0f) {
        return false;
    }
    *out_w = 0;
    *out_h = 0;
    *out_buf = NULL;

    @autoreleasepool {
        NSString *text = [NSString stringWithUTF8String:text_utf8];
        if (!text || text.length == 0) {
            return false;
        }
        CTFontRef font = yap_create_ui_font((CGFloat)font_px);
        if (!font) {
            return false;
        }

        NSDictionary *attrs = @{
            (__bridge id)kCTFontAttributeName: (__bridge id)font,
            (__bridge id)kCTForegroundColorAttributeName: (__bridge id)[[NSColor whiteColor] CGColor],
        };
        NSAttributedString *attr_str = [[NSAttributedString alloc] initWithString:text attributes:attrs];
        CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)attr_str);
        CFRelease(font);
        if (!line) {
            return false;
        }

        CGFloat ascent = 0, descent = 0, leading = 0;
        double typo_w = CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
        uint32_t w = (uint32_t)ceil(typo_w) + 2;
        uint32_t h = (uint32_t)ceil(ascent + descent) + 2;
        if (w < 2 || h < 2 || w > 2048 || h > 512) {
            CFRelease(line);
            return false;
        }

        size_t total = (size_t)w * (size_t)h;
        uint8_t *buf = (uint8_t *)calloc(total, 1);
        if (!buf) {
            CFRelease(line);
            return false;
        }

        CGColorSpaceRef cs = CGColorSpaceCreateDeviceGray();
        CGContextRef ctx = CGBitmapContextCreate(buf, w, h, 8, w, cs, (CGBitmapInfo)kCGImageAlphaNone);
        CGColorSpaceRelease(cs);
        if (!ctx) {
            free(buf);
            CFRelease(line);
            return false;
        }

        CGContextSetAllowsAntialiasing(ctx, true);
        CGContextSetShouldAntialias(ctx, true);
        CGContextSetAllowsFontSmoothing(ctx, true);
        CGContextSetShouldSmoothFonts(ctx, false);
        CGContextSetGrayFillColor(ctx, 1.0, 1.0);
        CGContextSetTextPosition(ctx, 1.0, ceil(descent) + 1.0);
        CTLineDraw(line, ctx);

        CGContextRelease(ctx);
        CFRelease(line);

        *out_w = w;
        *out_h = h;
        *out_buf = buf;
        return true;
    }
}

// ---------------------------------------------------------------------------
// Native Non-Activating NSPanel Dynamic Island Overlay
// ---------------------------------------------------------------------------

static NSScreen *yap_screen_for_mouse(void) {
    NSPoint mouse = [NSEvent mouseLocation];
    for (NSScreen *screen in [NSScreen screens]) {
        if (NSPointInRect(mouse, screen.frame)) {
            return screen;
        }
    }
    return [NSScreen mainScreen] ?: [[NSScreen screens] firstObject];
}

void *yap_mac_overlay_create(void) {
    __block NSPanel *panel = nil;
    yap_run_on_main_sync(^{
        NSRect frame = NSMakeRect(0, 0, 320, 96);
        panel = [[NSPanel alloc]
            initWithContentRect:frame
                      styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        panel.level = NSPopUpMenuWindowLevel;
        panel.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorIgnoresCycle;
        panel.opaque = NO;
        panel.backgroundColor = [NSColor clearColor];
        panel.hasShadow = NO;
        panel.ignoresMouseEvents = YES;
        panel.hidesOnDeactivate = NO;
        panel.releasedWhenClosed = NO;

        NSView *view = panel.contentView;
        if (view) {
            view.wantsLayer = YES;
            if (view.layer) {
                view.layer.contentsGravity = kCAGravityResizeAspect;
                view.layer.backgroundColor = [[NSColor clearColor] CGColor];
            }
        }
    });
    if (!panel) {
        return NULL;
    }
    return (__bridge_retained void *)panel;
}

void yap_mac_overlay_present(
    void *handle,
    const uint8_t *rgba_premul,
    uint32_t px_w,
    uint32_t px_h,
    float scale,
    bool style_is_notch
) {
    if (!handle || !rgba_premul || px_w == 0 || px_h == 0) {
        return;
    }
    size_t byte_len = (size_t)px_w * (size_t)px_h * 4;
    NSData *pixelData = [NSData dataWithBytes:rgba_premul length:byte_len];
    float safe_scale = (scale >= 0.5f && scale <= 5.0f) ? scale : 2.0f;

    NSPanel *panel = (__bridge NSPanel *)handle;
    yap_run_on_main_sync(^{
        if (!panel) return;

        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)pixelData);
        CGBitmapInfo bitmapInfo = (CGBitmapInfo)kCGImageAlphaPremultipliedLast | (CGBitmapInfo)kCGBitmapByteOrder32Big;
        CGImageRef img = CGImageCreate(
            px_w,
            px_h,
            8,
            32,
            (size_t)px_w * 4,
            cs,
            bitmapInfo,
            provider,
            NULL,
            false,
            kCGRenderingIntentDefault
        );
        CGDataProviderRelease(provider);
        CGColorSpaceRelease(cs);
        if (!img) return;

        CGFloat logical_w = (CGFloat)px_w / (CGFloat)safe_scale;
        CGFloat logical_h = (CGFloat)px_h / (CGFloat)safe_scale;

        NSScreen *screen = yap_screen_for_mouse();
        if (screen) {
            NSRect screen_frame = screen.frame;
            NSRect visible_frame = screen.visibleFrame;
            CGFloat origin_x = screen_frame.origin.x + (screen_frame.size.width - logical_w) * 0.5;
            CGFloat origin_y;
            if (style_is_notch) {
                // Hug the top bezel / menu bar area without awkward forehead gap.
                origin_y = NSMaxY(screen_frame) - logical_h + 14.0;
            } else {
                // Bottom pill centered neatly above the Dock.
                origin_y = visible_frame.origin.y + 8.0;
            }
            [panel setFrame:NSMakeRect(origin_x, origin_y, logical_w, logical_h) display:YES];
        }

        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        if (panel.contentView && panel.contentView.layer) {
            panel.contentView.layer.contentsScale = (CGFloat)safe_scale;
            panel.contentView.layer.contents = (__bridge id)img;
        }
        [CATransaction commit];
        CGImageRelease(img);

        if (!panel.visible) {
            [panel orderFrontRegardless];
        }
    });
}

void yap_mac_overlay_hide(void *handle) {
    if (!handle) return;
    NSPanel *panel = (__bridge NSPanel *)handle;
    yap_run_on_main_sync(^{
        if (!panel) return;
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        if (panel.contentView && panel.contentView.layer) {
            panel.contentView.layer.contents = nil;
        }
        [CATransaction commit];
        [panel orderOut:nil];
    });
}

void yap_mac_overlay_destroy(void *handle) {
    if (!handle) return;
    NSPanel *panel = (__bridge_transfer NSPanel *)handle;
    yap_run_on_main_sync(^{
        if (panel.contentView && panel.contentView.layer) {
            panel.contentView.layer.contents = nil;
        }
        [panel close];
    });
}
