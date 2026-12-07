// AppKit view for the ZS-16 editor. It shows the panel as a CALayer image (no OpenGL, so it
// can't disturb the GL context of hosts such as VCV Rack) and forwards input to Rust
// (src/macos_editor.rs) through Tbd16ViewCallbacks.
//
// The host may destroy the view while one of its methods is still running: a file dialog or a
// context menu spins the run loop. Under ARC `self` is not retained inside a method, so every
// entry point takes a strong reference with KEEP_SELF_ALIVE first.

#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#include <stdint.h>

#define KEEP_SELF_ALIVE \
    __attribute__((objc_precise_lifetime, unused)) Tbd16HostView *keepAlive_ = self

typedef struct Tbd16ViewCallbacks {
    void *user_data;
    // Returns 1 if a new premultiplied RGBA8 frame was rendered into (*out_rgba, *out_w, *out_h), 0 if unchanged.
    int  (*on_tick)(void *user_data, const uint8_t **out_rgba, uint32_t *out_w, uint32_t *out_h);
    void (*on_mouse_move)(void *user_data, float nx, float ny);
    void (*on_mouse_down)(void *user_data, float nx, float ny, int32_t click_count);
    void (*on_mouse_drag)(void *user_data, float nx, float ny);
    void (*on_mouse_up)(void *user_data);
    void (*on_scroll)(void *user_data, float nx, float ny, float delta_y);
    // A key went down or up. key_code is the macOS virtual key code (a physical position);
    // modifier keys arrive here too, one per side. Auto-repeats are not sent.
    void (*on_key)(void *user_data, uint16_t key_code, int32_t is_down);
    // The view lost keyboard focus: key-up events will not arrive for keys still held.
    void (*on_focus_lost)(void *user_data);
    void (*on_file_drop)(void *user_data, const char *utf8_path);
    void (*on_menu_action)(void *user_data, int32_t action_id);
} Tbd16ViewCallbacks;

@interface Tbd16HostView : NSView <NSDraggingDestination> {
    Tbd16ViewCallbacks _cb;
    NSTimer *_timer;
    NSTrackingArea *_trackingArea;
    CGColorSpaceRef _colorSpace;
    // Device-dependent modifier bits (left/right Shift, Option, Control, Command) last reported.
    NSUInteger _modBits;
    __weak NSWindow *_observedWindow;
}
- (instancetype)initWithFrame:(NSRect)frame callbacks:(Tbd16ViewCallbacks)cb;
- (void)teardown;
- (void)presentFrameIfNeeded;
@end

// Device-dependent modifier bits (IOKit's NX_DEVICE*KEYMASK) and their virtual key codes.
static const struct { NSUInteger bit; uint16_t key_code; } kModifierKeys[] = {
    {0x00000002, 56}, // left Shift
    {0x00000004, 60}, // right Shift
    {0x00000020, 58}, // left Option
    {0x00000040, 61}, // right Option
    {0x00000001, 59}, // left Control
    {0x00002000, 62}, // right Control
    {0x00000008, 55}, // left Command
    {0x00000010, 54}, // right Command
};

@implementation Tbd16HostView

- (instancetype)initWithFrame:(NSRect)frame callbacks:(Tbd16ViewCallbacks)cb {
    self = [super initWithFrame:frame];
    if (self) {
        _cb = cb;
        _colorSpace = CGColorSpaceCreateDeviceRGB();

        self.wantsLayer = YES;
        self.layer.contentsGravity = kCAGravityResizeAspect;
        self.layer.magnificationFilter = kCAFilterLinear;
        self.layer.minificationFilter = kCAFilterTrilinear;
        CGColorRef bg = CGColorCreateGenericRGB(0.10, 0.11, 0.12, 1.0);
        self.layer.backgroundColor = bg;
        CGColorRelease(bg);

        [self registerForDraggedTypes:@[NSPasteboardTypeFileURL]];

        // Draw the first frame now so the window never shows blank.
        [self presentFrameIfNeeded];

        // 30 Hz redraw, in common modes so it keeps running during menu and scroll tracking.
        __weak Tbd16HostView *weakSelf = self;
        _timer = [NSTimer timerWithTimeInterval:(1.0 / 30.0) repeats:YES block:^(NSTimer * _Nonnull t) {
            (void)t;
            Tbd16HostView *strongSelf = weakSelf;
            if (strongSelf) {
                [strongSelf presentFrameIfNeeded];
            }
        }];
        [[NSRunLoop mainRunLoop] addTimer:_timer forMode:NSRunLoopCommonModes];
    }
    return self;
}

- (void)dealloc {
    [self teardown];
    if (_colorSpace) {
        CGColorSpaceRelease(_colorSpace);
        _colorSpace = NULL;
    }
}

- (void)teardown {
    [self stopObservingWindow];
    if (_timer) {
        [_timer invalidate];
        _timer = nil;
    }
    _cb.user_data = NULL;
}

- (BOOL)isFlipped {
    return YES;
}

- (BOOL)acceptsFirstResponder {
    return YES;
}

- (BOOL)resignFirstResponder {
    KEEP_SELF_ALIVE;
    [self reportFocusLost];
    return [super resignFirstResponder];
}

- (void)reportFocusLost {
    _modBits = 0;
    if (!_cb.user_data || !_cb.on_focus_lost) return;
    _cb.on_focus_lost(_cb.user_data);
    [self presentFrameIfNeeded];
}

- (void)stopObservingWindow {
    NSWindow *w = _observedWindow;
    if (w) {
        [[NSNotificationCenter defaultCenter] removeObserver:self
                                                        name:NSWindowDidResignKeyNotification
                                                      object:w];
        _observedWindow = nil;
    }
}

- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    [self stopObservingWindow];
    NSWindow *w = self.window;
    if (w) {
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(windowDidResignKey:)
                                                     name:NSWindowDidResignKeyNotification
                                                   object:w];
        _observedWindow = w;
    }
}

- (void)windowDidResignKey:(NSNotification *)note {
    KEEP_SELF_ALIVE;
    (void)note;
    [self reportFocusLost];
}

- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    (void)event;
    return YES;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_trackingArea) {
        [self removeTrackingArea:_trackingArea];
        _trackingArea = nil;
    }
    _trackingArea = [[NSTrackingArea alloc]
        initWithRect:self.bounds
             options:(NSTrackingMouseMoved | NSTrackingActiveInKeyWindow | NSTrackingActiveAlways | NSTrackingInVisibleRect)
               owner:self
            userInfo:nil];
    [self addTrackingArea:_trackingArea];
}

- (void)normalizedPoint:(NSEvent *)event outX:(float *)nx outY:(float *)ny {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    NSRect b = self.bounds;
    CGFloat side = MIN(b.size.width, b.size.height);
    if (side < 1.0) side = 1.0;
    CGFloat ox = (b.size.width - side) * 0.5;
    CGFloat oy = (b.size.height - side) * 0.5;
    *nx = (float)((pt.x - ox) / side);
    *ny = (float)((pt.y - oy) / side);
}

- (void)presentFrameIfNeeded {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_tick) return;

    const uint8_t *rgba = NULL;
    uint32_t w = 0, h = 0;
    int changed = _cb.on_tick(_cb.user_data, &rgba, &w, &h);
    if (!changed || !rgba || w == 0 || h == 0) return;

    size_t bytes_per_row = (size_t)w * 4;
    size_t total_bytes = bytes_per_row * (size_t)h;
    NSData *copyData = [NSData dataWithBytes:rgba length:total_bytes];
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)copyData);
    if (!provider) return;

    CGBitmapInfo bitmapInfo = kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast;
    CGImageRef image = CGImageCreate(
        w,
        h,
        8,
        32,
        bytes_per_row,
        _colorSpace,
        bitmapInfo,
        provider,
        NULL,
        true,
        kCGRenderingIntentDefault
    );
    CGDataProviderRelease(provider);
    if (!image) return;

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    self.layer.contents = (__bridge id)image;
    [CATransaction commit];
    CGImageRelease(image);
}

- (void)mouseMoved:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_mouse_move) return;
    float nx = 0, ny = 0;
    [self normalizedPoint:event outX:&nx outY:&ny];
    _cb.on_mouse_move(_cb.user_data, nx, ny);
    [self presentFrameIfNeeded];
}

// Reports each modifier key whose state differs from the last report. Called on every event,
// so a modifier held down before the view had focus is picked up on the first click.
- (void)syncModifiersFromEvent:(NSEvent *)event {
    if (!_cb.user_data || !_cb.on_key) return;
    NSUInteger bits = event.modifierFlags & 0x207F;
    NSUInteger changed = bits ^ _modBits;
    if (!changed) return;
    _modBits = bits;
    for (size_t i = 0; i < sizeof(kModifierKeys) / sizeof(kModifierKeys[0]); i++) {
        if (changed & kModifierKeys[i].bit) {
            _cb.on_key(_cb.user_data, kModifierKeys[i].key_code, (bits & kModifierKeys[i].bit) ? 1 : 0);
        }
    }
}

- (void)mouseDown:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    [self.window makeFirstResponder:self];
    [self syncModifiersFromEvent:event];
    if (!_cb.user_data || !_cb.on_mouse_down) return;
    float nx = 0, ny = 0;
    [self normalizedPoint:event outX:&nx outY:&ny];
    _cb.on_mouse_down(_cb.user_data, nx, ny, (int32_t)event.clickCount);
    [self presentFrameIfNeeded];
}

- (void)mouseDragged:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_mouse_drag) return;
    float nx = 0, ny = 0;
    [self normalizedPoint:event outX:&nx outY:&ny];
    _cb.on_mouse_drag(_cb.user_data, nx, ny);
    [self presentFrameIfNeeded];
}

- (void)mouseUp:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    (void)event;
    if (!_cb.user_data || !_cb.on_mouse_up) return;
    _cb.on_mouse_up(_cb.user_data);
    [self presentFrameIfNeeded];
}

- (void)scrollWheel:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    [self syncModifiersFromEvent:event];
    if (!_cb.user_data || !_cb.on_scroll) return;
    float nx = 0, ny = 0;
    [self normalizedPoint:event outX:&nx outY:&ny];
    float dy = (float)event.scrollingDeltaY;
    if (event.hasPreciseScrollingDeltas) {
        dy *= 0.25f;
    }
    _cb.on_scroll(_cb.user_data, nx, ny, dy);
    [self presentFrameIfNeeded];
}

- (void)rightMouseDown:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_menu_action) return;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"ZS-16"];

    NSMenuItem *i7 = [[NSMenuItem alloc] initWithTitle:@"Browse Sound Presets (Shift+X)" action:@selector(onMenuItem:) keyEquivalent:@""];
    i7.tag = 7; i7.target = self; [menu addItem:i7];

    NSMenuItem *i8 = [[NSMenuItem alloc] initWithTitle:@"Browse Track Kits (Shift+Y)" action:@selector(onMenuItem:) keyEquivalent:@""];
    i8.tag = 8; i8.target = self; [menu addItem:i8];

    NSMenuItem *i9 = [[NSMenuItem alloc] initWithTitle:@"Browse SD Card Samples" action:@selector(onMenuItem:) keyEquivalent:@""];
    i9.tag = 9; i9.target = self; [menu addItem:i9];

    [menu addItem:[NSMenuItem separatorItem]];

    NSMenuItem *i10 = [[NSMenuItem alloc] initWithTitle:@"Save Active Track Preset to User Library" action:@selector(onMenuItem:) keyEquivalent:@""];
    i10.tag = 10; i10.target = self; [menu addItem:i10];

    NSMenuItem *i11 = [[NSMenuItem alloc] initWithTitle:@"Save Current 16-Track Kit to User Library" action:@selector(onMenuItem:) keyEquivalent:@""];
    i11.tag = 11; i11.target = self; [menu addItem:i11];

    NSMenuItem *i12 = [[NSMenuItem alloc] initWithTitle:@"Sample Audio Input -> Active Track (Option+R)" action:@selector(onMenuItem:) keyEquivalent:@""];
    i12.tag = 12; i12.target = self; [menu addItem:i12];

    NSMenuItem *i13 = [[NSMenuItem alloc] initWithTitle:@"Toggle DAW MIDI Out (All Tracks / Ext Only)" action:@selector(onMenuItem:) keyEquivalent:@""];
    i13.tag = 13; i13.target = self; [menu addItem:i13];

    [menu addItem:[NSMenuItem separatorItem]];

    NSMenuItem *i6 = [[NSMenuItem alloc] initWithTitle:@"Load WAV Sample from Disk..." action:@selector(onMenuItem:) keyEquivalent:@""];
    i6.tag = 6; i6.target = self; [menu addItem:i6];

    NSMenuItem *i1 = [[NSMenuItem alloc] initWithTitle:@"Load Firmware / .uf2 / .bin / .dylib / .json..." action:@selector(onMenuItem:) keyEquivalent:@""];
    i1.tag = 1; i1.target = self; [menu addItem:i1];

    NSMenuItem *i2 = [[NSMenuItem alloc] initWithTitle:@"Load Sample ROM (.tbd)..." action:@selector(onMenuItem:) keyEquivalent:@""];
    i2.tag = 2; i2.target = self; [menu addItem:i2];

    NSMenuItem *i3 = [[NSMenuItem alloc] initWithTitle:@"Load Kit / Preset (.json)..." action:@selector(onMenuItem:) keyEquivalent:@""];
    i3.tag = 3; i3.target = self; [menu addItem:i3];

    [menu addItem:[NSMenuItem separatorItem]];

    NSMenuItem *i4 = [[NSMenuItem alloc] initWithTitle:@"Open CTAG Plugin Browser" action:@selector(onMenuItem:) keyEquivalent:@""];
    i4.tag = 4; i4.target = self; [menu addItem:i4];

    NSMenuItem *i5 = [[NSMenuItem alloc] initWithTitle:@"Reset to Default Groovebox" action:@selector(onMenuItem:) keyEquivalent:@""];
    i5.tag = 5; i5.target = self; [menu addItem:i5];

    [NSMenu popUpContextMenu:menu withEvent:event forView:self];
}

- (void)onMenuItem:(NSMenuItem *)sender {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_menu_action) return;
    _cb.on_menu_action(_cb.user_data, (int32_t)sender.tag);
    [self presentFrameIfNeeded];
}

- (void)flagsChanged:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    [self syncModifiersFromEvent:event];
    [self presentFrameIfNeeded];
}

- (void)keyDown:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_key) {
        [super keyDown:event];
        return;
    }
    [self syncModifiersFromEvent:event];
    // Command shortcuts belong to the host.
    if (event.modifierFlags & NSEventModifierFlagCommand) {
        [super keyDown:event];
        return;
    }
    if (event.isARepeat) {
        return;
    }
    _cb.on_key(_cb.user_data, event.keyCode, 1);
    [self presentFrameIfNeeded];
}

- (void)keyUp:(NSEvent *)event {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_key) {
        [super keyUp:event];
        return;
    }
    [self syncModifiersFromEvent:event];
    _cb.on_key(_cb.user_data, event.keyCode, 0);
    [self presentFrameIfNeeded];
}

- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
    (void)sender;
    return NSDragOperationCopy;
}

- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    KEEP_SELF_ALIVE;
    if (!_cb.user_data || !_cb.on_file_drop) return NO;
    NSPasteboard *pb = [sender draggingPasteboard];
    NSArray<NSURL *> *urls = [pb readObjectsForClasses:@[[NSURL class]] options:@{NSPasteboardURLReadingFileURLsOnlyKey: @YES}];
    for (NSURL *url in urls) {
        if (url.isFileURL && url.path) {
            _cb.on_file_drop(_cb.user_data, url.path.UTF8String);
        }
    }
    [self presentFrameIfNeeded];
    return YES;
}

@end

void *tbd16_macos_view_create(void *parent_nsview, uint32_t width, uint32_t height, Tbd16ViewCallbacks cb) {
    id candidate = (__bridge id)parent_nsview;
    if (![candidate isKindOfClass:[NSView class]]) {
        NSLog(@"ZS-16: host parent %p is not an NSView; no editor view created", parent_nsview);
        return NULL;
    }
    NSView *parent = candidate;

    NSRect frame = NSMakeRect(0, 0, (CGFloat)width, (CGFloat)height);
    Tbd16HostView *view = [[Tbd16HostView alloc] initWithFrame:frame callbacks:cb];
    view.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [parent addSubview:view];
    return (__bridge_retained void *)view;
}

void tbd16_macos_view_destroy(void *view_ptr) {
    if (!view_ptr) return;
    Tbd16HostView *view = (__bridge_transfer Tbd16HostView *)view_ptr;
    [view teardown];
    [view removeFromSuperview];
}
