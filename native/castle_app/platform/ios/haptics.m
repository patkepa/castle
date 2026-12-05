#import <UIKit/UIKit.h>

// Plays one impact on the Taptic Engine. `style` follows
// UIImpactFeedbackStyle: 0 light, 1 medium, 2 heavy, 3 soft, 4 rigid.
// Each style keeps one prepared generator, so later taps start promptly.
void castle_haptic_impact(long style, double intensity) {
    static UIImpactFeedbackGenerator *generators[5];
    if (style < 0 || style > 4) return;
    UIImpactFeedbackGenerator *generator = generators[style];
    if (!generator) {
        generator = [[UIImpactFeedbackGenerator alloc]
            initWithStyle:(UIImpactFeedbackStyle)style];
        generators[style] = generator;
    }
    [generator impactOccurredWithIntensity:intensity];
    [generator prepare];
}

// Plays UIKit's success notification, as after something is saved.
void castle_haptic_success(void) {
    static UINotificationFeedbackGenerator *generator;
    if (!generator) generator = [[UINotificationFeedbackGenerator alloc] init];
    [generator notificationOccurred:UINotificationFeedbackTypeSuccess];
    [generator prepare];
}
