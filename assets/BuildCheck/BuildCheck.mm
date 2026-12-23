#import <TargetConditionals.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#else
#import <UIKit/UIKit.h>
#endif

#include <array>
#include <cstdio>
#include <cstring>
#include <numeric>
#include <span>

// consteval and std::span deliberately require C++20, not just a version label.
consteval int BCCompileTimeCheck() {
    std::array<int, 5> values{1, 2, 3, 4, 5};
    int total = 0;
    for (int value : values) total += value * value;
    return total;
}
static_assert(BCCompileTimeCheck() == 55);

struct BCTestResult {
    long standard;
    int compileTime;
    int runtime;
    bool passed() const { return standard >= 202002L && compileTime == 55 && runtime == 15; }
};

static BCTestResult BCRunTests() {
    std::array<int, 5> values{1, 2, 3, 4, 5};
    std::span<const int> view(values);
    return {__cplusplus, BCCompileTimeCheck(), std::accumulate(view.begin(), view.end(), 0)};
}

static NSString *BCArchitecture() {
#if defined(__arm64__) || defined(__aarch64__)
    return @"arm64 · Apple Silicon";
#elif defined(__x86_64__)
    return @"x86_64 · Intel";
#else
    return @"其他架构";
#endif
}

static NSString *BCPlatform() {
#if TARGET_OS_OSX
    return @"macOS · AppKit";
#elif TARGET_OS_SIMULATOR
    return @"iOS 模拟器 · UIKit";
#else
    return @"iOS 真机 · UIKit";
#endif
}

static NSArray<NSArray<NSString *> *> *BCRows(BCTestResult result) {
    return @[
        @[@"运行平台", BCPlatform()],
        @[@"当前架构", BCArchitecture()],
        @[@"系统版本", NSProcessInfo.processInfo.operatingSystemVersionString],
        @[@"C++ 标准", [NSString stringWithFormat:@"C++20 · __cplusplus = %ld", result.standard]],
        @[@"编译期检查", [NSString stringWithFormat:@"consteval 平方和：%d / 预期 55", result.compileTime]],
        @[@"运行期检查", [NSString stringWithFormat:@"span + accumulate：%d / 预期 15", result.runtime]]
    ];
}

static NSString *BCTimeText() {
    NSDateFormatter *formatter = [NSDateFormatter new];
    formatter.locale = [NSLocale localeWithLocaleIdentifier:@"zh_CN"];
    formatter.dateFormat = @"HH:mm:ss";
    return [@"最近验证：" stringByAppendingString:[formatter stringFromDate:NSDate.date]];
}

#if TARGET_OS_OSX

@interface BCViewController : NSViewController
@property(nonatomic, strong) NSTextField *status;
@property(nonatomic, strong) NSTextField *timeLabel;
@property(nonatomic, strong) NSMutableArray<NSTextField *> *values;
@end

@implementation BCViewController
- (NSTextField *)label:(NSString *)text size:(CGFloat)size weight:(NSFontWeight)weight {
    NSTextField *label = [NSTextField wrappingLabelWithString:text];
    label.font = [NSFont systemFontOfSize:size weight:weight];
    label.textColor = NSColor.labelColor;
    label.selectable = YES;
    return label;
}
- (void)loadView {
    self.view = [NSView new];
    self.view.wantsLayer = YES;
    self.values = [NSMutableArray new];
    NSStackView *content = [NSStackView new];
    content.orientation = NSUserInterfaceLayoutOrientationVertical;
    content.alignment = NSLayoutAttributeLeading;
    content.spacing = 12;
    content.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:content];
    [NSLayoutConstraint activateConstraints:@[
        [content.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor constant:32],
        [content.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor constant:-32],
        [content.topAnchor constraintEqualToAnchor:self.view.topAnchor constant:28],
        [content.bottomAnchor constraintLessThanOrEqualToAnchor:self.view.bottomAnchor constant:-24]
    ]];

    NSImageView *icon = [NSImageView new];
    icon.image = [NSImage imageWithSystemSymbolName:@"checkmark.seal.fill" accessibilityDescription:@"编译验证"];
    icon.symbolConfiguration = [NSImageSymbolConfiguration configurationWithPointSize:36 weight:NSFontWeightMedium];
    icon.contentTintColor = NSColor.systemBlueColor;
    [icon.heightAnchor constraintEqualToConstant:44].active = YES;
    [icon.widthAnchor constraintEqualToConstant:44].active = YES;
    [content addArrangedSubview:icon];
    [content addArrangedSubview:[self label:@"BuildCheck" size:29 weight:NSFontWeightSemibold]];
    NSTextField *intro = [self label:@"VCMacRemoteBuilder · V.Chord.Yu" size:13 weight:NSFontWeightRegular];
    intro.textColor = NSColor.secondaryLabelColor;
    [content addArrangedSubview:intro];
    self.status = [self label:@"正在验证…" size:14 weight:NSFontWeightSemibold];
    [content addArrangedSubview:self.status];

    NSBox *card = [NSBox new];
    card.boxType = NSBoxCustom;
    card.borderType = NSLineBorder;
    card.borderWidth = 1;
    card.borderColor = NSColor.separatorColor;
    card.fillColor = NSColor.controlBackgroundColor;
    card.cornerRadius = 14;
    card.contentViewMargins = NSZeroSize;
    [content addArrangedSubview:card];
    [card.widthAnchor constraintEqualToAnchor:content.widthAnchor].active = YES;
    NSStackView *rows = [NSStackView new];
    rows.orientation = NSUserInterfaceLayoutOrientationVertical;
    rows.alignment = NSLayoutAttributeLeading;
    rows.spacing = 13;
    rows.translatesAutoresizingMaskIntoConstraints = NO;
    [card.contentView addSubview:rows];
    [NSLayoutConstraint activateConstraints:@[
        [rows.leadingAnchor constraintEqualToAnchor:card.contentView.leadingAnchor constant:20],
        [rows.trailingAnchor constraintEqualToAnchor:card.contentView.trailingAnchor constant:-20],
        [rows.topAnchor constraintEqualToAnchor:card.contentView.topAnchor constant:18],
        [rows.bottomAnchor constraintEqualToAnchor:card.contentView.bottomAnchor constant:-18]
    ]];
    for (NSArray<NSString *> *row in BCRows(BCRunTests())) {
        NSStackView *line = [NSStackView new];
        line.orientation = NSUserInterfaceLayoutOrientationVertical;
        line.alignment = NSLayoutAttributeLeading;
        line.spacing = 3;
        NSTextField *key = [self label:row[0] size:11 weight:NSFontWeightRegular];
        key.textColor = NSColor.secondaryLabelColor;
        NSTextField *value = [self label:row[1] size:13 weight:NSFontWeightMedium];
        [line addArrangedSubview:key];
        [line addArrangedSubview:value];
        [rows addArrangedSubview:line];
        [line.widthAnchor constraintEqualToAnchor:rows.widthAnchor].active = YES;
        [value.widthAnchor constraintEqualToAnchor:line.widthAnchor].active = YES;
        [self.values addObject:value];
    }
    NSButton *button = [NSButton buttonWithTitle:@"重新验证" target:self action:@selector(verify:)];
    button.bezelStyle = NSBezelStyleRounded;
    button.controlSize = NSControlSizeLarge;
    button.keyEquivalent = @"\r";
    button.bezelColor = NSColor.systemBlueColor;
    [content addArrangedSubview:button];
    self.timeLabel = [self label:@"" size:11 weight:NSFontWeightRegular];
    self.timeLabel.textColor = NSColor.secondaryLabelColor;
    [content addArrangedSubview:self.timeLabel];
    [self verify:nil];
}
- (void)verify:(id)sender {
    (void)sender;
    BCTestResult result = BCRunTests();
    self.status.stringValue = result.passed() ? @"全部检查通过" : @"检查未通过，请核对构建环境";
    self.status.textColor = result.passed() ? NSColor.systemBlueColor : NSColor.systemRedColor;
    NSArray *rows = BCRows(result);
    for (NSUInteger i = 0; i < self.values.count; ++i) self.values[i].stringValue = rows[i][1];
    self.timeLabel.stringValue = BCTimeText();
}
@end

@interface BCAppDelegate : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSWindow *window;
@end

@implementation BCAppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    (void)notification;
    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 600, 710)
                                            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                                      NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
                                              backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"BuildCheck";
    self.window.minSize = NSMakeSize(520, 710);
    self.window.backgroundColor = NSColor.windowBackgroundColor;
    self.window.contentViewController = [BCViewController new];
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    NSMenu *menu = [NSMenu new];
    NSMenuItem *application = [NSMenuItem new];
    [menu addItem:application];
    NSMenu *submenu = [[NSMenu alloc] initWithTitle:@"BuildCheck"];
    [submenu addItemWithTitle:@"退出 BuildCheck" action:@selector(terminate:) keyEquivalent:@"q"];
    application.submenu = submenu;
    NSApp.mainMenu = menu;
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
    (void)sender;
    return YES;
}
@end

int main(int argc, char *argv[]) {
    @autoreleasepool {
        for (int i = 1; i < argc; ++i) {
            if (std::strcmp(argv[i], "--self-test") == 0) {
                BCTestResult result = BCRunTests();
                std::printf("BuildCheck self-test: %s\n", result.passed() ? "PASS" : "FAIL");
                for (NSArray<NSString *> *row in BCRows(result))
                    std::printf("%s: %s\n", row[0].UTF8String, row[1].UTF8String);
                return result.passed() ? 0 : 1;
            }
        }
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        __attribute__((objc_precise_lifetime)) BCAppDelegate *delegate = [BCAppDelegate new];
        app.delegate = delegate;
        [app run];
    }
    return 0;
}

#else

@interface BCViewController : UIViewController
@property(nonatomic, strong) UILabel *status;
@property(nonatomic, strong) UILabel *timeLabel;
@property(nonatomic, strong) NSMutableArray<UILabel *> *values;
@end

@implementation BCViewController
- (UILabel *)label:(NSString *)text style:(UIFontTextStyle)style {
    UILabel *label = [UILabel new];
    label.text = text;
    label.font = [UIFont preferredFontForTextStyle:style];
    label.adjustsFontForContentSizeCategory = YES;
    label.textColor = UIColor.labelColor;
    label.numberOfLines = 0;
    return label;
}
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemGroupedBackgroundColor;
    self.values = [NSMutableArray new];
    UIScrollView *scroll = [UIScrollView new];
    scroll.translatesAutoresizingMaskIntoConstraints = NO;
    scroll.alwaysBounceVertical = YES;
    [self.view addSubview:scroll];
    [NSLayoutConstraint activateConstraints:@[
        [scroll.leadingAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.leadingAnchor],
        [scroll.trailingAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.trailingAnchor],
        [scroll.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor],
        [scroll.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.bottomAnchor]
    ]];
    UIStackView *content = [UIStackView new];
    content.axis = UILayoutConstraintAxisVertical;
    content.spacing = 15;
    content.translatesAutoresizingMaskIntoConstraints = NO;
    [scroll addSubview:content];
    [NSLayoutConstraint activateConstraints:@[
        [content.leadingAnchor constraintEqualToAnchor:scroll.contentLayoutGuide.leadingAnchor constant:22],
        [content.trailingAnchor constraintEqualToAnchor:scroll.contentLayoutGuide.trailingAnchor constant:-22],
        [content.topAnchor constraintEqualToAnchor:scroll.contentLayoutGuide.topAnchor constant:24],
        [content.bottomAnchor constraintEqualToAnchor:scroll.contentLayoutGuide.bottomAnchor constant:-24],
        [content.widthAnchor constraintEqualToAnchor:scroll.frameLayoutGuide.widthAnchor constant:-44]
    ]];
    UIImageSymbolConfiguration *symbol = [UIImageSymbolConfiguration configurationWithPointSize:40 weight:UIImageSymbolWeightMedium];
    UIImageView *icon = [[UIImageView alloc] initWithImage:[UIImage systemImageNamed:@"checkmark.seal.fill" withConfiguration:symbol]];
    icon.tintColor = UIColor.systemBlueColor;
    icon.contentMode = UIViewContentModeLeft;
    icon.isAccessibilityElement = YES;
    icon.accessibilityLabel = @"编译验证";
    [icon.heightAnchor constraintEqualToConstant:48].active = YES;
    [content addArrangedSubview:icon];
    [content addArrangedSubview:[self label:@"BuildCheck" style:UIFontTextStyleLargeTitle]];
    UILabel *intro = [self label:@"本机编译验证\n系统界面与 C++20，一次看清。" style:UIFontTextStyleSubheadline];
    intro.textColor = UIColor.secondaryLabelColor;
    [content addArrangedSubview:intro];
    self.status = [self label:@"正在验证…" style:UIFontTextStyleHeadline];
    [content addArrangedSubview:self.status];

    UIView *card = [UIView new];
    card.backgroundColor = UIColor.secondarySystemGroupedBackgroundColor;
    card.layer.cornerRadius = 18;
    card.layer.cornerCurve = kCACornerCurveContinuous;
    [content addArrangedSubview:card];
    UIStackView *rows = [UIStackView new];
    rows.axis = UILayoutConstraintAxisVertical;
    rows.spacing = 16;
    rows.translatesAutoresizingMaskIntoConstraints = NO;
    [card addSubview:rows];
    [NSLayoutConstraint activateConstraints:@[
        [rows.leadingAnchor constraintEqualToAnchor:card.leadingAnchor constant:20],
        [rows.trailingAnchor constraintEqualToAnchor:card.trailingAnchor constant:-20],
        [rows.topAnchor constraintEqualToAnchor:card.topAnchor constant:20],
        [rows.bottomAnchor constraintEqualToAnchor:card.bottomAnchor constant:-20]
    ]];
    for (NSArray<NSString *> *row in BCRows(BCRunTests())) {
        UIStackView *line = [UIStackView new];
        line.axis = UILayoutConstraintAxisVertical;
        line.spacing = 4;
        UILabel *key = [self label:row[0] style:UIFontTextStyleCaption1];
        key.textColor = UIColor.secondaryLabelColor;
        UILabel *value = [self label:row[1] style:UIFontTextStyleBody];
        [line addArrangedSubview:key];
        [line addArrangedSubview:value];
        [rows addArrangedSubview:line];
        [self.values addObject:value];
    }
    UIButtonConfiguration *configuration = [UIButtonConfiguration filledButtonConfiguration];
    configuration.title = @"重新验证";
    configuration.image = [UIImage systemImageNamed:@"arrow.clockwise"];
    configuration.imagePadding = 8;
    configuration.baseBackgroundColor = UIColor.systemBlueColor;
    configuration.cornerStyle = UIButtonConfigurationCornerStyleLarge;
    configuration.contentInsets = NSDirectionalEdgeInsetsMake(15, 20, 15, 20);
    UIButton *button = [UIButton buttonWithConfiguration:configuration primaryAction:nil];
    [button addTarget:self action:@selector(verify:) forControlEvents:UIControlEventTouchUpInside];
    [content addArrangedSubview:button];
    self.timeLabel = [self label:@"" style:UIFontTextStyleCaption1];
    self.timeLabel.textColor = UIColor.secondaryLabelColor;
    self.timeLabel.textAlignment = NSTextAlignmentCenter;
    [content addArrangedSubview:self.timeLabel];
    [self verify:nil];
}
- (void)verify:(id)sender {
    (void)sender;
    BCTestResult result = BCRunTests();
    self.status.text = result.passed() ? @"全部检查通过" : @"检查未通过，请核对构建环境";
    self.status.textColor = result.passed() ? UIColor.systemBlueColor : UIColor.systemRedColor;
    NSArray *rows = BCRows(result);
    for (NSUInteger i = 0; i < self.values.count; ++i) self.values[i].text = rows[i][1];
    self.timeLabel.text = BCTimeText();
}
@end

@interface BCSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation BCSceneDelegate
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
    (void)session;
    (void)options;
    if (![scene isKindOfClass:UIWindowScene.class]) return;
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window.rootViewController = [BCViewController new];
    [self.window makeKeyAndVisible];
}
@end

@interface BCAppDelegate : UIResponder <UIApplicationDelegate>
@end

@implementation BCAppDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)launchOptions {
    (void)application;
    (void)launchOptions;
    return YES;
}
- (UISceneConfiguration *)application:(UIApplication *)application configurationForConnectingSceneSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
    (void)application;
    (void)options;
    UISceneConfiguration *configuration = [[UISceneConfiguration alloc] initWithName:@"Default Configuration" sessionRole:session.role];
    configuration.delegateClass = BCSceneDelegate.class;
    return configuration;
}
@end

int main(int argc, char *argv[]) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(BCAppDelegate.class));
    }
}
#endif
