#import <GameController/GameController.h>
#include <stdbool.h>

// Keep in sync with Reading in src/input.rs. GameController normalizes
// the diamond by position, even on pads with different printed button names.
typedef struct {
    float dpad[2], left[2], right[2];
    bool south, east, west, north;
    bool l1, r1, l2, r2, l3, r3, menu, options;
} Reading;

typedef void (*SendReading)(Reading);

// One controller owns the controls (including the microphone hold) at a time.
// Notifications and changes are serialized on the main queue.
static GCController *current;

static void attach(GCController *controller, SendReading send) {
    GCExtendedGamepad *pad = controller.extendedGamepad;
    if (current || !pad) return;
    current = controller;
    controller.handlerQueue = dispatch_get_main_queue();
    // A held button on reconnect must not start a fresh recording.
    __block bool talkArmed = !pad.buttonY.pressed;
    pad.valueChangedHandler = ^(GCExtendedGamepad *p, GCControllerElement * __unused element) {
        if (p != current.extendedGamepad) return;
        if (!p.buttonY.pressed) talkArmed = true;
        send((Reading){
            .dpad = {p.dpad.xAxis.value, p.dpad.yAxis.value},
            .left = {p.leftThumbstick.xAxis.value, p.leftThumbstick.yAxis.value},
            .right = {p.rightThumbstick.xAxis.value, p.rightThumbstick.yAxis.value},
            .south = p.buttonA.pressed, .east = p.buttonB.pressed,
            .west = p.buttonX.pressed, .north = talkArmed && p.buttonY.pressed,
            .l1 = p.leftShoulder.pressed, .r1 = p.rightShoulder.pressed,
            .l2 = p.leftTrigger.pressed, .r2 = p.rightTrigger.pressed,
            .l3 = p.leftThumbstickButton.pressed, .r3 = p.rightThumbstickButton.pressed,
            .menu = p.buttonMenu.pressed, .options = p.buttonOptions.pressed,
        });
    };
}

void castle_controller_start(SendReading send, void (*disconnect)(void)) {
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    [center addObserverForName:GCControllerDidConnectNotification object:nil
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
            attach(note.object, send);
        }];
    [center addObserverForName:GCControllerDidDisconnectNotification object:nil
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
            if (note.object != current) return;
            current.extendedGamepad.valueChangedHandler = nil;
            current = nil;
            disconnect();
            for (GCController *pad in GCController.controllers) {
                if (pad != note.object) attach(pad, send);
            }
        }];
    for (GCController *pad in GCController.controllers) attach(pad, send);
}
