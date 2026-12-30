#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <objc/runtime.h>

// GPUI's path API has no lifetime token for a security-scoped URL. Let Files
// import copies and export completed files, never leak a provider URL to a writer.
typedef void (*GPUIPathReply)(void *, const char *const *, size_t, const char *);

@interface GPUIFileRequest : NSObject <UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate>
@property(nonatomic) void *context;
@property(nonatomic) GPUIPathReply reply;
- (void)finish:(NSArray<NSURL *> *)urls error:(NSString *)error;
- (void)present:(UIViewController *)controller;
@end

@implementation GPUIFileRequest
- (void)finish:(NSArray<NSURL *> *)urls error:(NSString *)error {
    if (!_reply) return;
    GPUIPathReply reply = _reply;
    _reply = NULL;
    if (error || urls.count == 0) {
        reply(_context, NULL, 0, error.UTF8String);
        return;
    }
    const char **paths = calloc(urls.count, sizeof(*paths));
    if (!paths) {
        reply(_context, NULL, 0, "Could not read the file selection.");
        return;
    }
    for (NSUInteger i = 0; i < urls.count; ++i) {
        if (!urls[i].isFileURL || !(paths[i] = urls[i].fileSystemRepresentation)) {
            error = @"The selected document is unavailable.";
            break;
        }
    }
    reply(_context, paths, urls.count, error.UTF8String);
    free(paths);
}

- (void)dealloc {
    // The host window can disappear without a delegate callback.
    if (_reply) _reply(_context, NULL, 0, NULL);
}

- (void)present:(UIViewController *)controller {
    UIViewController *root = nil;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (scene.activationState != UISceneActivationStateForegroundActive ||
            ![scene isKindOfClass:UIWindowScene.class]) continue;
        root = ((UIWindowScene *)scene).keyWindow.rootViewController;
        if (root) break;
    }
    if (!root || !root.view.window) {
        [self finish:nil error:@"There is no active window for the file dialog."];
        return;
    }
    UIViewController *other = root.presentedViewController;
    if (other.isBeingDismissed) {
        // Recovery chains the import picker and the save dialog.
        if ([other.transitionCoordinator animateAlongsideTransition:nil
            completion:^(id<UIViewControllerTransitionCoordinatorContext> context) {
                dispatch_async(dispatch_get_main_queue(), ^{ [self present:controller]; });
            }]) return;
    }
    if (other) {
        [self finish:nil error:@"Close the current dialog and try again."];
        return;
    }
    // Both picker delegates are weak. UIAlertController owns its presentation
    // delegate and asserts if we replace it. Its actions retain the request.
    if ([controller isKindOfClass:UIDocumentPickerViewController.class]) {
        objc_setAssociatedObject(controller, @selector(present:), self, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        ((UIDocumentPickerViewController *)controller).delegate = self;
        controller.presentationController.delegate = self;
    }
    [root presentViewController:controller animated:YES completion:nil];
}

- (void)documentPicker:(UIDocumentPickerViewController *)picker
    didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    [self finish:urls error:nil];
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)picker {
    [self finish:nil error:nil];
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)controller {
    [self finish:nil error:nil];
}
@end

static GPUIFileRequest *request(void *context, GPUIPathReply reply) {
    GPUIFileRequest *result = [GPUIFileRequest new];
    result.context = context;
    result.reply = reply;
    return result;
}

void gpui_pick_files(void *context, GPUIPathReply reply, bool files, bool folders,
                     bool multiple, const char *prompt) {
    NSString *title = [NSString stringWithUTF8String:prompt];
    dispatch_async(dispatch_get_main_queue(), ^{
        GPUIFileRequest *owner = request(context, reply);
        NSMutableArray<UTType *> *types = [NSMutableArray array];
        if (files) [types addObject:UTTypeData];
        if (folders) [types addObject:UTTypeFolder];
        if (!types.count) {
            [owner finish:nil error:@"No selectable file types."];
            return;
        }
        UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
            initForOpeningContentTypes:types asCopy:YES];
        picker.allowsMultipleSelection = multiple;
        picker.title = title;
        [owner present:picker];
    });
}

void gpui_export_file(void *context, GPUIPathReply reply, const char *path) {
    NSURL *file = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
    dispatch_async(dispatch_get_main_queue(), ^{
        GPUIFileRequest *owner = request(context, reply);
        UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
            initForExportingURLs:@[file] asCopy:YES];
        [owner present:picker];
    });
}

void gpui_save_path(void *context, GPUIPathReply reply, const char *suggestion) {
    NSString *name = [NSString stringWithUTF8String:suggestion];
    dispatch_async(dispatch_get_main_queue(), ^{
        GPUIFileRequest *owner = request(context, reply);
        NSFileManager *manager = NSFileManager.defaultManager;
        NSURL *documents = [manager URLForDirectory:NSDocumentDirectory inDomain:NSUserDomainMask
            appropriateForURL:nil create:YES error:nil];
        if (!documents) {
            [owner finish:nil error:@"Could not access the app's Documents folder."];
            return;
        }
        UIAlertController *dialog = [UIAlertController alertControllerWithTitle:@"Save in Castle"
            message:@"Choose a new name. The file will be available in the Castle folder in Files."
            preferredStyle:UIAlertControllerStyleAlert];
        [dialog addTextFieldWithConfigurationHandler:^(UITextField *field) {
            field.text = name;
            field.autocorrectionType = UITextAutocorrectionTypeNo;
            field.clearButtonMode = UITextFieldViewModeWhileEditing;
        }];
        [dialog addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel
            handler:^(UIAlertAction *action) { [owner finish:nil error:nil]; }]];
        __weak UITextField *field = dialog.textFields.firstObject;
        [dialog addAction:[UIAlertAction actionWithTitle:@"Save" style:UIAlertActionStyleDefault
            handler:^(UIAlertAction *action) {
                NSString *filename = [field.text stringByTrimmingCharactersInSet:
                    NSCharacterSet.whitespaceAndNewlineCharacterSet];
                if (!filename.length || [filename hasPrefix:@"."] ||
                    [filename rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"/:\\"]].location != NSNotFound) {
                    [owner finish:nil error:@"Choose a valid filename without slashes or colons."];
                    return;
                }
                if (name.pathExtension.length && ![filename.pathExtension.lowercaseString isEqualToString:name.pathExtension.lowercaseString])
                    filename = [filename stringByAppendingPathExtension:name.pathExtension];
                NSURL *file = [documents URLByAppendingPathComponent:filename isDirectory:NO];
                if ([manager fileExistsAtPath:file.path]) {
                    [owner finish:nil error:@"That name already exists. Choose another filename."];
                    return;
                }
                [owner finish:@[file] error:nil];
            }]];
        [owner present:dialog];
    });
}
