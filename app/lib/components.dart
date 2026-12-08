/// Reusable flutter UI components
library;

import 'dart:async' show Timer, unawaited;
import 'dart:io' show Platform;
import 'dart:math' show max, min;

import 'package:app_rs_dart/ffi/api.dart' show FiatCurrency, FiatRate;
import 'package:flutter/cupertino.dart'
    show CupertinoScrollBehavior, CupertinoSliverRefreshControl;
import 'package:flutter/foundation.dart' show ValueListenable, clampDouble;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show MaxLengthEnforcement;
import 'package:lexeapp/address_format.dart' as address_format;
import 'package:lexeapp/clipboard.dart' show LxClipboard;
import 'package:lexeapp/currency_format.dart' as currency_format;
import 'package:lexeapp/input_formatter.dart' show MaxUtf8BytesInputFormatter;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/show_qr.dart' show InteractiveQrImage;
import 'package:lexeapp/string_ext.dart';
import 'package:lexeapp/style.dart'
    show Fonts, LxBreakpoints, LxColors, LxIcons, LxRadius, Space;
import 'package:lexeapp/types.dart' show BalanceKind, BalanceState, FiatAmount;
import 'package:lexeapp/url.dart' as url;

// TODO(phlip9): frb no longer exposing consts?
// ignore: constant_identifier_names
const int MAX_PAYMENT_NOTE_BYTES = 512;

/// Maximum note length shown in app input fields, in characters.
///
/// We also enforce [`MAX_PAYMENT_NOTE_BYTES`] (512 UTF-8 bytes) via
/// [`MaxUtf8BytesInputFormatter`] to match LDK's `invreq_payer_note` limit,
/// which truncates overlong notes.
// ignore: constant_identifier_names
const int MAX_OFFER_PAYMENT_NOTE_CHARS = 200;

typedef VoidContextCallback = void Function(BuildContext);

const InputDecoration baseInputDecoration = InputDecoration(
  hintStyle: TextStyle(color: LxColors.grey750),
  filled: true,
  fillColor: LxColors.clearB0,
  // hoverColor: LxColors.clearB50,
  // Remove left and right padding so we have more room for
  // amount text.
  contentPadding: EdgeInsets.symmetric(vertical: Space.s300),
  // errorBorder: InputBorder.none,
  focusedBorder: InputBorder.none,
  // focusedErrorBorder: InputBorder.none,
  disabledBorder: InputBorder.none,
  enabledBorder: InputBorder.none,
);

/// A more robust body for a [Scaffold]. Use this widget when you expect the
/// body area to almost always be in view, but can gracefully handle smaller
/// viewports (like when the onscreen keyboard pops up).
///
/// * An optional `bottom` widget is available that will expand to fill as much
///   of the remaining viewport as possible. Use this if you want to e.g. anchor
///   some buttons to the bottom of the screen, but still have them scroll with
///   the body when the viewport is small.
///
///   This behavior contrasts with e.g. a TabBar, which instead stays fixed to
///   the bottom, is always visible on top, and forces body content to scroll
///   underneath.
///
/// * If you need Slivers for the body widgets, then use `bodySlivers` instead
///   of `body`. `bodySlivers` only accepts Sliver widgets and `body` only
///   accepts Box widgets.
///
/// NOTE(phlip9): There seem to be multiple ways to accomplish this and I'm not
/// really sure which is "best".
class ScrollableSinglePageBody extends StatelessWidget {
  const ScrollableSinglePageBody({
    super.key,
    this.body,
    this.bodySlivers,
    this.useFullWidth = false,
    this.padding = const EdgeInsets.symmetric(horizontal: Space.s600),
    this.bottom,
    this.bottomAlignment = Alignment.bottomCenter,
    this.bottomPadding = const EdgeInsets.only(bottom: Space.s600),
  }) : // can't both be non-null
       assert(body == null || bodySlivers == null);

  /// If true, this page will always use the full screen width. Otherwise, by
  /// default, the page will be centered with a max-width on larger screens.
  final bool useFullWidth;

  final List<Widget>? body;
  final List<Widget>? bodySlivers;

  final EdgeInsets padding;
  final Widget? bottom;
  final Alignment bottomAlignment;
  final EdgeInsets bottomPadding;

  @override
  Widget build(BuildContext context) {
    const maxWidth = LxBreakpoints.mobile;

    // Calculate left-right margin so page is centered with at most maxWidth
    final EdgeInsets innerPadding;
    if (!this.useFullWidth) {
      final width = MediaQuery.sizeOf(context).width;

      innerPadding = (width <= maxWidth)
          ? EdgeInsets.zero
          : EdgeInsets.symmetric(horizontal: 0.5 * (width - maxWidth));
    } else {
      innerPadding = EdgeInsets.zero;
    }

    final body = this.body;
    final bodySlivers = this.bodySlivers;
    final bottom = this.bottom;

    // Keep the bottom widgets clear of system insets, like Android's
    // navigation bar, which edge-to-edge pages draw underneath.
    final bottomInset = MediaQuery.paddingOf(context).bottom;
    final bottomPadding = this.bottomPadding.copyWith(
      bottom: max(this.bottomPadding.bottom, bottomInset + Space.s200),
    );

    final sliversPrePadding = <Widget>[
      // The primary body widgets (if sliver widgets).
      if (bodySlivers != null) ...bodySlivers,
      // The primary body widgets (if box widgets).
      if (body != null && body.length >= 2) SliverList.list(children: body),
      if (body != null && body.length == 1)
        SliverToBoxAdapter(child: body.first),
      // The bottom widgets; these expand to fill the available space.
      if (bottom != null)
        SliverFillRemaining(
          hasScrollBody: false,
          child: Align(
            alignment: this.bottomAlignment,
            child: Padding(padding: bottomPadding, child: bottom),
          ),
        ),
    ];

    final List<Widget> slivers = (!this.useFullWidth)
        ? sliversPrePadding
              .map(
                (sliver) => SliverPadding(
                  padding: innerPadding,
                  sliver: SliverConstrainedCrossAxis(
                    maxExtent: maxWidth,
                    sliver: sliver,
                  ),
                ),
              )
              .toList()
        : sliversPrePadding;

    return Padding(
      padding: this.padding,
      child: CustomScrollView(
        primary: true,
        slivers: slivers,
        scrollBehavior: const CupertinoScrollBehavior(),
      ),
    );
  }
}

/// Add this sliver as the first child of a [ScrollableSinglePageBody] or
/// [CustomScrollView] to enable pull-to-refresh in that scrollable.
///
/// This pull-to-refresh doesn't provide any visual feedback, just a haptic
/// buzz when the refresh is armed.
class SliverPullToRefresh extends CupertinoSliverRefreshControl {
  SliverPullToRefresh({super.key, required VoidCallback? onRefresh})
    : super(
        builder: null,
        refreshIndicatorExtent: 0.0,
        onRefresh: (onRefresh != null) ? (() async => onRefresh()) : null,
      );
}

/// Start a new multistep UI flow.
///
/// This widget enables the Back button vs Close button logic, where the back
/// button takes you back one page in the flow and the close button closes exits
/// the flow entirely.
///
/// It works by creating a new child [Navigator] to contain the pages within the
/// flow. The back button pops pages from this child [Navigator], while the
/// close button pops the whole stack from the parent [Navigator].
class MultistepFlow<T> extends StatelessWidget {
  const MultistepFlow({super.key, required this.builder});

  final WidgetBuilder builder;

  @override
  Widget build(BuildContext context) {
    final parentNavigator = Navigator.of(context);

    return Navigator(
      onGenerateRoute: (RouteSettings settings) {
        return _PopToParentRoute<T>(
          parentNavigator: parentNavigator,
          settings: settings,
          builder: this.builder,
        );
      },
    );
  }
}

/// A [MaterialPageRoute] that opens without animating in, for a page the user
/// arrives at from outside the app. It still animates out.
class DirectPageRoute<T> extends MaterialPageRoute<T> {
  DirectPageRoute({required super.builder});

  @override
  Duration get transitionDuration => Duration.zero;
}

/// A tiny wrapper around [MaterialPageRoute] that just propagates the results
/// of the current [Navigator.pop] to a [parentNavigator].
class _PopToParentRoute<T> extends MaterialPageRoute<T> {
  _PopToParentRoute({
    required super.builder,
    super.settings,
    required this.parentNavigator,
  });

  final NavigatorState parentNavigator;

  @override
  bool didPop(T? result) {
    final superDidPop = super.didPop(result);
    this.parentNavigator.pop(result);
    return superDidPop;
  }

  /// maybePop => always pop
  @override
  RoutePopDisposition get popDisposition => RoutePopDisposition.pop;
}

/// It animates into a shortened button with a loading indicator inside when
/// we're e.g. sending a payment request and awaiting the response.
class AnimatedFillButton extends StatefulWidget {
  const AnimatedFillButton({
    super.key,
    required this.onTap,
    required this.loading,
    required this.label,
    required this.icon,
    this.style,
  });

  final VoidCallback? onTap;
  final bool loading;
  final Widget label;
  final Widget icon;
  final ButtonStyle? style;

  bool get enabled => this.onTap != null;

  @override
  State<AnimatedFillButton> createState() => _AnimatedFillButtonState();
}

class _AnimatedFillButtonState extends State<AnimatedFillButton> {
  @override
  Widget build(BuildContext context) {
    final loading = this.widget.loading;

    // When we're loading, we:
    // (1) shorten and disable the button width
    // (2) replace the button label with a loading indicator
    // (3) hide the button icon

    return AnimatedContainer(
      duration: const Duration(milliseconds: 200),
      curve: Curves.decelerate,
      // We need to set a maximum width, since we can't interpolate between an
      // unbounded width and a finite width.
      width: (!loading) ? 450.0 : Space.s900,
      child: LxFilledButton(
        // Disable the button while loading.
        onTap: (!loading) ? this.widget.onTap : null,
        label: AnimatedSwitcher(
          duration: const Duration(milliseconds: 150),
          child: (!loading)
              ? this.widget.label
              : const Center(
                  child: SizedBox.square(
                    dimension: Fonts.size400,
                    child: CircularProgressIndicator(
                      strokeWidth: 2.0,
                      color: LxColors.clearB200,
                    ),
                  ),
                ),
        ),
        icon: AnimatedOpacity(
          opacity: (!loading) ? 1.0 : 0.0,
          duration: const Duration(milliseconds: 150),
          child: this.widget.icon,
        ),
        style: this.widget.style,
      ),
    );
  }
}

/// A simple colored box that we can show while some real content is loading.
///
/// The `width` and `height` are optional. If left `null`, that dimension will
/// be determined by the parent `Widget`'s constraints.
///
/// Don't use this widget to replace [Text]. Use the specialized
/// [FilledTextPlaceholder], which handles font sizing and baseline alignment
/// properly.
class FilledPlaceholder extends StatelessWidget {
  const FilledPlaceholder({
    super.key,
    this.color = LxColors.grey850,
    this.width = double.infinity,
    this.height = double.infinity,
    this.borderRadius = LxRadius.r200,
    this.child,
  });

  final Color color;
  final double width;
  final double height;
  final double borderRadius;
  final Widget? child;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: this.width,
    height: this.height,
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: this.color,
        borderRadius: BorderRadius.circular(this.borderRadius),
      ),
      child: this.child,
    ),
  );
}

/// A simple colored box that we can show while we wait for some text content to
/// load.
///
/// Like [FilledPlaceholder] but specialized for replacing [Text].
///
/// It contains an inner `Text(" ", style: this.style)`, so it has perfect
/// height sizing and generates an accurate text baseline for e.g.
/// [CrossAxisAlignment.baseline] to align against.
///
// TODO(phlip9): there's probably a more efficient way to get _just_ the sizing
// and baseline generation from `Text`, but this works for now.
class FilledTextPlaceholder extends StatelessWidget {
  const FilledTextPlaceholder({
    super.key,
    this.color = LxColors.grey850,
    this.width = double.infinity,
    this.borderRadius = LxRadius.r200,
    this.style,
  });

  final Color color;
  final double width;
  final double borderRadius;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: this.width,
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: this.color,
        borderRadius: BorderRadius.circular(this.borderRadius),
      ),
      child: Text(
        " ",
        style: this.style,
        maxLines: 1,
        overflow: TextOverflow.clip,
      ),
    ),
  );
}

/// A simple colored box that we can show while we wait for some text content to
/// load.
///
/// Like [FilledTextPlaceholder] but works insids a [Text.rich] or [TextSpan].
class FilledTextPlaceholderSpan extends WidgetSpan {
  FilledTextPlaceholderSpan({
    super.style,
    Color color = LxColors.grey850,
    double width = double.infinity,
    double borderRadius = LxRadius.r200,
  }) : super(
         baseline: TextBaseline.alphabetic,
         alignment: PlaceholderAlignment.baseline,
         child: FilledTextPlaceholder(
           style: style,
           color: color,
           width: width,
           borderRadius: borderRadius,
         ),
       );
}

enum LxCloseButtonKind { closeFromTop, closeFromRoot, closeDrawer }

/// × - Close button, usually placed on the [AppBar].
///
/// Example usage:
///
/// * Close an independent leaf page
/// * Abort a partially completed, multi-step form
/// * Exit a modal popup
/// * Close an app drawer
class LxCloseButton extends StatelessWidget {
  const LxCloseButton({
    super.key,
    this.kind = LxCloseButtonKind.closeFromTop,
    this.isLeading = false,
  });

  final LxCloseButtonKind kind;
  final bool isLeading;

  void onTap(BuildContext context) {
    switch (this.kind) {
      case LxCloseButtonKind.closeFromTop:
        Navigator.of(context, rootNavigator: false).pop();
      case LxCloseButtonKind.closeFromRoot:
        Navigator.of(context, rootNavigator: true).pop();
      case LxCloseButtonKind.closeDrawer:
        Scaffold.of(context).closeDrawer();
    }
  }

  @override
  Widget build(BuildContext context) {
    final button = IconButton(
      icon: const Icon(LxIcons.close),
      onPressed: () => this.onTap(context),
    );

    if (this.isLeading) {
      return Padding(
        padding: const EdgeInsets.only(left: Space.leadingTweakLeftPadding),
        child: button,
      );
    } else {
      return button;
    }
  }
}

/// ← - Back button, usually placed on the [AppBar] to go back a page in a
/// sub-flow.
///
/// Example usage:
///
/// * Go back to the previous page In a multi-step form.
class LxBackButton extends StatelessWidget {
  const LxBackButton({super.key, this.isLeading = false});

  final bool isLeading;

  @override
  Widget build(BuildContext context) {
    final button = IconButton(
      icon: const Icon(LxIcons.back),
      onPressed: () => Navigator.of(context).maybePop(),
    );

    if (this.isLeading) {
      return Padding(
        padding: const EdgeInsets.only(left: Space.leadingTweakLeftPadding),
        child: button,
      );
    } else {
      return button;
    }
  }
}

/// ⟳ - Animated refresh button, usually placed on the [AppBar] to refresh the
/// page contents.
///
/// Takes a [ValueNotifier<bool>] which notifies this button of the current
/// refresh state (idle or refreshing).
//
// TODO(phlip9): I'd prefer the refresh button itself spin while we're loading,
// as it'd make a cleaner animation IMO. However, it will take too long atm.
class LxRefreshButton extends StatelessWidget {
  const LxRefreshButton({
    super.key,
    required this.isRefreshing,
    required this.triggerRefresh,
  });

  final ValueListenable<bool> isRefreshing;
  final VoidCallback triggerRefresh;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: this.isRefreshing,
    builder: (_context, isRefreshing, _child) => IconButton(
      // disable while we're refreshing.
      onPressed: (isRefreshing) ? null : this.triggerRefresh,

      // animate icon to a spinner while we're refreshing.
      icon: AnimatedSwitcher(
        duration: const Duration(milliseconds: 150),
        child: (!isRefreshing)
            ? const Icon(LxIcons.refresh)
            : const SizedBox.square(
                dimension: Fonts.size500,
                child: CircularProgressIndicator(
                  strokeWidth: 3.0,
                  color: LxColors.fgTertiary,
                ),
              ),
      ),
    ),
  );
}

class BackgroundErrorButton extends StatelessWidget {
  const BackgroundErrorButton({super.key, required this.hasErrors, this.onTap});

  final ValueListenable<bool> hasErrors;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: this.hasErrors,
    builder: (_context, hasErrors, _child) => IconButton(
      onPressed: this.onTap,
      icon: AnimatedOpacity(
        duration: const Duration(milliseconds: 150),
        opacity: (hasErrors) ? 1.0 : 0.0,
        child: (hasErrors) ? const Icon(LxIcons.warning) : const SizedBox(),
      ),
    ),
  );
}

/// An outlined button with an icon. Used as a secondary action button.
///
/// It's like the standard `OutlinedButton.icon`, but the text is properly
/// centered in the button and the icon is right aligned.
class LxFilledButton extends StatelessWidget {
  /// Standard white-bg, black-fg, filled button.
  const LxFilledButton({
    super.key,
    required this.onTap,
    this.label,
    this.icon,
    this.style,
  });

  /// Primary emphasis button. moneyGoUp-bg, white-fg, filled button.
  LxFilledButton.tonal({
    super.key,
    required this.onTap,
    this.label,
    this.icon,
    ButtonStyle? style,
  }) : this.style = ButtonStyle(
         foregroundColor: WidgetStateProperty.resolveWith(
           (states) => (!states.contains(WidgetState.disabled))
               ? LxColors.grey1000
               : null,
         ),
         backgroundColor: WidgetStateProperty.resolveWith(
           (states) => (!states.contains(WidgetState.disabled))
               ? LxColors.moneyGoUp
               : null,
         ),
         iconColor: const WidgetStatePropertyAll(LxColors.grey1000),
       ).merge(style);

  /// High emphasis button. black-bg, white-fg, filled button.
  LxFilledButton.strong({
    super.key,
    required this.onTap,
    this.label,
    this.icon,
    ButtonStyle? style,
  }) : this.style = ButtonStyle(
         foregroundColor: WidgetStateProperty.resolveWith(
           (states) => (!states.contains(WidgetState.disabled))
               ? LxColors.background
               : null,
         ),
         backgroundColor: WidgetStateProperty.resolveWith(
           (states) => (!states.contains(WidgetState.disabled))
               ? LxColors.foreground
               : null,
         ),
         iconColor: const WidgetStatePropertyAll(LxColors.grey1000),
         overlayColor: const WidgetStatePropertyAll(LxColors.clearW200),
       ).merge(style);

  final Widget? label;
  final Widget? icon;
  final VoidCallback? onTap;
  final ButtonStyle? style;

  @override
  Widget build(BuildContext context) {
    return FilledButton(
      onPressed: this.onTap,
      style: this.style,
      child: ButtonChild(label: this.label, icon: this.icon),
    );
  }
}

/// An outlined button with an icon. Used as a secondary action button.
///
/// It's like the standard `OutlinedButton.icon`, but the text is properly
/// centered in the button and the icon is right aligned.
class LxOutlinedButton extends StatelessWidget {
  const LxOutlinedButton({
    super.key,
    required this.onTap,
    this.label,
    this.icon,
    this.style,
  });

  final Widget? label;
  final Widget? icon;
  final VoidCallback? onTap;
  final ButtonStyle? style;

  @override
  Widget build(BuildContext context) {
    return OutlinedButton(
      onPressed: this.onTap,
      style: this.style,
      child: ButtonChild(label: this.label, icon: this.icon),
    );
  }
}

class ButtonChild extends StatelessWidget {
  const ButtonChild({super.key, this.label, this.icon})
    : assert(label != null || icon != null);

  final Widget? label;
  final Widget? icon;

  @override
  Widget build(BuildContext context) {
    final label = this.label;
    final icon = this.icon;

    if (label == null) {
      return icon!;
    }

    if (icon == null) {
      return label;
    }

    return Stack(
      alignment: Alignment.center,
      children: [
        label,
        Align(alignment: Alignment.centerRight, child: icon),
      ],
    );
  }
}

class StackedButton extends StatelessWidget {
  const StackedButton({super.key, required this.button, required this.label});

  final Widget button;
  final String label;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        this.button,
        const SizedBox(height: Space.s400),
        Text(
          this.label,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size300,
            color: LxColors.foreground,
            fontVariations: [Fonts.weightSemiBold],
          ),
        ),
      ],
    );
  }
}

/// Heading/title text that sits directly beneath the AppBar.
class HeadingText extends StatelessWidget {
  const HeadingText({
    super.key,
    required this.text,
    this.padding = const EdgeInsets.only(top: Space.s400, bottom: Space.s200),
  });

  final String text;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: this.padding,
      child: Text(
        this.text,
        style: const TextStyle(
          fontSize: Fonts.size600,
          fontVariations: [Fonts.weightMedium],
          letterSpacing: -0.5,
          height: 1.0,
        ),
      ),
    );
  }
}

class SubheadingText extends StatelessWidget {
  const SubheadingText({super.key, required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    return Text(
      this.text,
      style: Fonts.fontUI.copyWith(
        color: LxColors.grey600,
        fontSize: Fonts.size300,
        height: 1.2,
      ),
    );
  }
}

/// A single row showing the user's lightning / channel balance or on-chain
/// balance. Ex: two are beneath the unified balance on the main wallet screen.
class SubBalanceRow extends ItemizedAmountRow {
  factory SubBalanceRow({
    Key? key,
    required BalanceKind kind,
    required BalanceState balance,
  }) {
    return SubBalanceRow._(
      key: key,
      fiatAmount: balance.byKindFiat(kind),
      satsAmount: balance.byKindSats(kind),
      title: switch (kind) {
        BalanceKind.onchain => "On-chain",
        BalanceKind.lightning => "Lightning",
      },
      subtitle: "BTC",
      icon: ListIcon.byBalanceKind(kind),
    );
  }

  const SubBalanceRow._({
    required super.key,
    required super.fiatAmount,
    required super.satsAmount,
    required super.title,
    required super.subtitle,
    required super.icon,
  });
}

class ItemizedAmountRow extends StatelessWidget {
  const ItemizedAmountRow({
    super.key,
    required this.fiatAmount,
    required this.satsAmount,
    required this.title,
    required this.subtitle,
    required this.icon,
  });

  final FiatAmount? fiatAmount;
  final int? satsAmount;

  final String title;
  final String subtitle;
  final Widget icon;

  @override
  Widget build(BuildContext context) {
    final fiatAmount = this.fiatAmount;
    final satsAmount = this.satsAmount;

    const satsSize = Fonts.size200;
    final satsStyle = Fonts.fontUI.copyWith(
      color: LxColors.grey700,
      fontSize: satsSize,
      fontVariations: [Fonts.weightMedium],
      fontFeatures: [Fonts.featTabularNumbers],
      letterSpacing: -0.25,
    );
    final satsOrPlaceholder = (satsAmount != null)
        ? Text(currency_format.formatSatsAmount(satsAmount), style: satsStyle)
        : FilledTextPlaceholder(width: Space.s800, style: satsStyle);

    const fiatSize = Fonts.size300;
    final fiatStyle = Fonts.fontUI.copyWith(
      color: LxColors.foreground,
      fontSize: fiatSize,
      fontVariations: [Fonts.weightMedium],
      fontFeatures: [Fonts.featTabularNumbers],
      letterSpacing: -0.25,
    );
    final fiatOrPlaceholder = (fiatAmount != null)
        ? SplitAmountText(
            amount: fiatAmount.amount,
            fiatName: fiatAmount.fiat,
            style: Fonts.fontUI.copyWith(
              color: LxColors.foreground,
              fontSize: fiatSize,
              fontVariations: [Fonts.weightMedium],
              fontFeatures: [Fonts.featTabularNumbers],
              letterSpacing: -0.25,
            ),
          )
        : FilledTextPlaceholder(width: Space.s900, style: fiatStyle);

    return ListTile(
      // list tile styling
      contentPadding: const EdgeInsets.symmetric(
        horizontal: Space.s0,
        vertical: Space.s0,
      ),
      horizontalTitleGap: Space.s200,
      minTileHeight: Space.s700,

      visualDensity: VisualDensity.standard,
      dense: true,

      // actual content
      leading: this.icon,

      // NOTE: we use a Row() in `title` and `subtitle` instead of `trailing` so
      // that the text baselines align properly.
      title: Padding(
        padding: const EdgeInsets.only(bottom: Space.s100),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.start,
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Text(
                this.title,
                style: Fonts.fontUI.copyWith(
                  fontSize: fiatSize,
                  color: LxColors.foreground,
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.only(left: Space.s200),
              child: fiatOrPlaceholder,
            ),
          ],
        ),
      ),

      subtitle: Row(
        mainAxisAlignment: MainAxisAlignment.start,
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          Expanded(
            child: Text(
              this.subtitle,
              style: Fonts.fontUI.copyWith(
                fontSize: satsSize,
                color: LxColors.fgTertiary,
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.only(left: Space.s200),
            child: satsOrPlaceholder,
          ),
        ],
      ),
    );
  }
}

/// A small Text-like widget that formats and displays a fiat amount so that
/// the fractional part is de-emphasized.
///
/// Ex: amount = 1234.56, fiatName = "USD"
///
/// display:     $1,234.56      (+): emphasized
///              ++++++---      (-): de-emphasized
class SplitAmountText extends StatelessWidget {
  const SplitAmountText({
    super.key,
    required this.amount,
    required this.fiatName,
    this.style,
    this.styleFract,
    this.textAlign,
    this.locale,
  });

  final double amount;
  final String fiatName;

  /// The base font style.
  final TextStyle? style;

  /// Styling for the deemphasized fractional part, applied on top of [style].
  final TextStyle? styleFract;

  final TextAlign? textAlign;

  /// Used for debugging
  final String? locale;

  @override
  Widget build(BuildContext context) {
    // ex: 1234.56 -> "$1,234.56" (locale dependent) -> ("$1,234", ".56")
    final (amountWhole, amountFract) = currency_format.formatFiatParts(
      this.amount,
      this.fiatName,
      locale: this.locale,
    );

    final TextStyle styleFract =
        this.styleFract ?? const TextStyle(color: LxColors.fgTertiary);

    return Text.rich(
      TextSpan(
        children: <TextSpan>[
          TextSpan(text: amountWhole),
          TextSpan(text: amountFract, style: styleFract),
        ],
        style: this.style,
      ),
      maxLines: 1,
      textAlign: this.textAlign,
    );
  }
}

/// Centered rich text wrapped so its lines are as even as possible, in no
/// more lines than it needs.
class BalancedText extends StatelessWidget {
  const BalancedText(this.span, {super.key});

  final InlineSpan span;

  /// The narrowest width at which the text still wraps into as few lines as at
  /// [maxWidth]. Each step lays it out just narrower than its longest line,
  /// which moves a word down, until that would take another line.
  double balancedWidth(BuildContext context, double maxWidth) {
    final painter = TextPainter(
      // Measure what `Text.rich` draws: the span over the default text style.
      text: TextSpan(
        style: DefaultTextStyle.of(context).style,
        children: [this.span],
      ),
      textAlign: TextAlign.center,
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
    );
    double longestLine() => painter.computeLineMetrics().fold(
      0.0,
      (longest, line) => max(longest, line.width),
    );

    painter.layout(maxWidth: maxWidth);
    final lines = painter.computeLineMetrics().length;
    var width = longestLine();
    while (true) {
      painter.layout(maxWidth: width - 0.5);
      if (painter.computeLineMetrics().length > lines) break;
      width = longestLine();
    }
    painter.dispose();

    // Round up so the drawn text can't wrap differently from the measured.
    return width.ceilToDouble();
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) => Center(
      heightFactor: 1,
      child: SizedBox(
        width: this.balancedWidth(context, constraints.maxWidth),
        child: Text.rich(this.span, textAlign: TextAlign.center),
      ),
    ),
  );
}

/// Text entry field for a user to set a payment's note or description.
class PaymentNoteInput extends StatefulWidget {
  const PaymentNoteInput({
    super.key,
    required this.fieldKey,
    required this.onSubmit,
    this.contentPadding,
    this.focusNode,
    this.initialNote,
    this.hintText = "Optional note (visible to you only)",
    this.isEnabled = true,
    this.maxLength = 200,
    this.textInputAction = TextInputAction.send,
  });

  final EdgeInsetsGeometry? contentPadding;
  final GlobalKey<FormFieldState<String>> fieldKey;
  final FocusNode? focusNode;
  final VoidCallback onSubmit;
  final String? initialNote;
  final String hintText;
  final bool isEnabled;
  final int maxLength;
  final TextInputAction textInputAction;

  @override
  State<PaymentNoteInput> createState() => _PaymentNoteInputState();
}

class _PaymentNoteInputState extends State<PaymentNoteInput> {
  final ValueNotifier<String> currentValue = ValueNotifier("");
  final ValueNotifier<bool> isTextFocused = ValueNotifier(false);
  final FocusNode fallbackTextFocus = FocusNode();

  FocusNode get textFocus => this.widget.focusNode ?? this.fallbackTextFocus;

  FocusNode getFocusNode(PaymentNoteInput widget) =>
      widget.focusNode ?? this.fallbackTextFocus;

  void onTextFocusChange() {
    this.isTextFocused.value = this.textFocus.hasFocus;
  }

  @override
  void initState() {
    super.initState();
    this.currentValue.value = this.widget.initialNote ?? "";
    this.textFocus.addListener(this.onTextFocusChange);
  }

  @override
  void didUpdateWidget(covariant PaymentNoteInput oldWidget) {
    super.didUpdateWidget(oldWidget);

    final oldFocus = this.getFocusNode(oldWidget);
    final newFocus = this.getFocusNode(this.widget);
    if (oldFocus != newFocus) {
      oldFocus.removeListener(this.onTextFocusChange);
      newFocus.addListener(this.onTextFocusChange);
      this.onTextFocusChange();
    }
  }

  @override
  void dispose() {
    this.textFocus.removeListener(this.onTextFocusChange);
    this.fallbackTextFocus.dispose();
    this.isTextFocused.dispose();
    this.currentValue.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.center,
          children: [
            Expanded(
              child: TextFormField(
                key: this.widget.fieldKey,
                focusNode: this.textFocus,
                // Disable the input field while the send request is pending.
                enabled: this.widget.isEnabled,
                initialValue: this.widget.initialNote,

                onChanged: (value) {
                  this.currentValue.value = value;
                },

                autofocus: false,
                keyboardType: TextInputType.text,
                textInputAction: this.widget.textInputAction,
                onEditingComplete: this.widget.onSubmit,
                maxLines: null,
                maxLength: this.widget.maxLength,
                maxLengthEnforcement: MaxLengthEnforcement.enforced,

                // Silently limit input to 512 bytes. This could be a little
                // confusing if the user inputs a ton of emojis or CJK characters
                // I guess.
                inputFormatters: const [
                  MaxUtf8BytesInputFormatter(maxBytes: MAX_PAYMENT_NOTE_BYTES),
                ],

                decoration: InputDecoration(
                  contentPadding: this.widget.contentPadding,
                  hintStyle: const TextStyle(color: LxColors.grey550),
                  hintText: this.widget.hintText,
                  // We build the counter outside the text field, so we can
                  // center the inline submit button.
                  counterText: "",
                  border: const OutlineInputBorder(),
                  enabledBorder: const OutlineInputBorder(
                    borderSide: BorderSide(color: LxColors.fgTertiary),
                  ),
                  focusedBorder: const OutlineInputBorder(
                    borderSide: BorderSide(color: LxColors.foreground),
                  ),
                ),

                style: Fonts.fontBody.copyWith(
                  fontSize: Fonts.size200,
                  height: 1.5,
                  color: LxColors.fgSecondary,
                  letterSpacing: -0.15,
                ),
              ),
            ),
            // Some phone keyboards are not clear how to "submit" a text field.
            // So we use an inline submit button to make it clear that the user
            // wants to submit the note.
            ValueListenableBuilder(
              valueListenable: this.isTextFocused,
              builder: (context, isTextFocused, child) {
                return ValueListenableBuilder<String>(
                  valueListenable: this.currentValue,
                  builder: (context, currentValue, child) {
                    return AnimatedOpacity(
                      opacity: isTextFocused ? 1.0 : 0.0,
                      duration: const Duration(milliseconds: 150),
                      child: isTextFocused
                          ? Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                const SizedBox(width: Space.s200),
                                SizedBox(
                                  width: 36.0,
                                  height: 36.0,
                                  child: IconButton(
                                    padding: EdgeInsets.zero,
                                    onPressed: this.widget.isEnabled
                                        ? this.widget.onSubmit
                                        : null,
                                    icon: const Icon(LxIcons.next, size: 20.0),
                                    style: IconButton.styleFrom(
                                      backgroundColor: LxColors.moneyGoUp,
                                      foregroundColor: LxColors.grey1000,
                                      disabledBackgroundColor: LxColors.grey700,
                                    ),
                                  ),
                                ),
                              ],
                            )
                          : const SizedBox.shrink(),
                    );
                  },
                );
              },
            ),
          ],
        ),
        // We add a custom counter widget because we want to display the submit
        // button centered to the text input. But, using the default counter
        // builder, increases the height size of the input making the centering
        // of the inline submit button difficult.
        ValueListenableBuilder(
          valueListenable: this.isTextFocused,
          builder: (context, isTextFocused, child) {
            return ValueListenableBuilder<String>(
              valueListenable: this.currentValue,
              builder: (context, currentValue, child) {
                final currentLength = currentValue.length;

                return Row(
                  children: [
                    Expanded(
                      child: AnimatedOpacity(
                        duration: const Duration(milliseconds: 150),
                        opacity: isTextFocused ? 1.0 : 0.0,
                        child: (isTextFocused && currentLength > 100)
                            ? Padding(
                                padding: const EdgeInsets.only(
                                  top: Space.s100,
                                  right: Space.s100,
                                ),
                                child: Text(
                                  "$currentLength/200",
                                  style: const TextStyle(
                                    fontSize: Fonts.size100,
                                    color: LxColors.grey550,
                                    height: 1.0,
                                  ),
                                  textAlign: TextAlign.end,
                                ),
                              )
                            : const SizedBox(
                                height: Fonts.size100 + Space.s100,
                              ),
                      ),
                    ),
                    const SizedBox(width: Space.s200 + 36.0),
                  ],
                );
              },
            );
          },
        ),
      ],
    );
  }
}

/// Lets the user search for and pick a fiat currency. Needs a bounded height,
/// which long lists fill and scroll within.
class FiatCurrencyPicker extends StatefulWidget {
  const FiatCurrencyPicker({
    super.key,
    required this.currencies,
    required this.selected,
    required this.onSelected,
    this.compact = false,
    this.errorMessage,
  });

  /// The currencies to pick from, or `null` while they load.
  final List<FiatCurrency>? currencies;

  /// The code of the currently selected currency.
  final String selected;

  /// Called with the picked code, even when it is already [selected].
  final ValueChanged<String> onSelected;

  /// Lay each currency out on one line, code beside name, fitting more before
  /// the list scrolls. Otherwise the code sits above the name.
  final bool compact;

  /// Shown between the search field and the list.
  final ErrorMessage? errorMessage;

  @override
  State<FiatCurrencyPicker> createState() => _FiatCurrencyPickerState();
}

class _FiatCurrencyPickerState extends State<FiatCurrencyPicker> {
  final ValueNotifier<String> query = ValueNotifier("");

  /// The currencies in display order, fixed once they are known so that
  /// picking one doesn't reorder the list.
  List<FiatCurrency>? ordered;

  @override
  void dispose() {
    this.query.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        // Fiat currency search
        InfoCard(
          children: [
            Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: Space.s400,
                vertical: Space.s200,
              ),
              child: Row(
                children: [
                  const Icon(
                    LxIcons.search,
                    size: Fonts.size400,
                    color: LxColors.fgTertiary,
                  ),
                  const SizedBox(width: Space.s300),
                  Expanded(
                    child: TextField(
                      autofocus: true,
                      onChanged: (query) => this.query.value = query,
                      autocorrect: false,
                      enableSuggestions: false,
                      style: const TextStyle(fontSize: Fonts.size300),
                      decoration: const InputDecoration.collapsed(
                        hintText: "Search",
                        hintStyle: TextStyle(color: LxColors.fgTertiary),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),

        // Error message
        ErrorMessageSection(this.widget.errorMessage),

        // Currencies matching the search. Long lists scroll within the card;
        // the cut-off last row hints that it scrolls.
        Flexible(
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: Space.s200),
            // Not an `InfoCard`, whose children can't shrink to fit.
            child: Card(
              clipBehavior: Clip.hardEdge,
              color: LxColors.grey1000,
              elevation: 0.0,
              margin: EdgeInsets.zero,
              // Inset the rows by about their own padding, so the first and
              // last sit as far from the card's edges as from each other.
              child: Padding(
                padding: EdgeInsets.symmetric(
                  vertical: this.widget.compact ? Space.s300 : Space.s300 / 2,
                ),
                child: ListenableBuilder(
                  listenable: this.query,
                  builder: (context, child) {
                    final query = this.query.value.trim().toLowerCase();
                    final selected = this.widget.selected;

                    final currencies = this.widget.currencies;
                    if (currencies != null) {
                      this.ordered ??= _orderCurrencies(currencies, selected);
                    }
                    final matches = (this.ordered ?? const [])
                        .where(
                          (currency) =>
                              currency.code.toLowerCase().contains(query) ||
                              currency.name.toLowerCase().contains(query),
                        )
                        .toList();
                    final status = (this.ordered == null)
                        ? "Loading currencies..."
                        : (matches.isEmpty)
                        ? "No matching currencies"
                        : null;
                    if (status != null) {
                      // Full width, so the card doesn't shrink to the text.
                      return SizedBox(
                        width: double.infinity,
                        child: Padding(
                          padding: const EdgeInsets.all(Space.s400),
                          child: Text(
                            status,
                            style: const TextStyle(color: LxColors.fgTertiary),
                          ),
                        ),
                      );
                    }

                    final rowHeight = this.widget.compact
                        ? _compactCurrencyRowHeight
                        : _currencyRowHeight;
                    return RadioGroup<String>(
                      groupValue: selected,
                      // The group only reports changes, so with toggleable
                      // tiles a tap on the current choice arrives as `null`.
                      // Report it as a pick of the current one, which lets a
                      // sheet close on it.
                      onChanged: (code) =>
                          this.widget.onSelected(code ?? selected),
                      // Constrains the `ListView` below precisely to avoid
                      // `shrinkWrap: true`, which sizes the list by its
                      // content. Since scrolling changes which rows are laid
                      // out, the list and the page above it would re-lay out
                      // on every scroll.
                      child: ConstrainedBox(
                        constraints: BoxConstraints(
                          maxHeight: min(450.0, matches.length * rowHeight),
                        ),
                        child: _ScrollEdgeFade(
                          color: LxColors.grey1000,
                          child: ListView.builder(
                            padding: EdgeInsets.zero,
                            itemExtent: rowHeight,
                            itemCount: matches.length,
                            itemBuilder: (context, index) => _FiatCurrencyRow(
                              currency: matches[index],
                              compact: this.widget.compact,
                            ),
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

/// A currency in the picker's list: the code over the name, or beside it when
/// [compact].
class _FiatCurrencyRow extends StatelessWidget {
  const _FiatCurrencyRow({required this.currency, required this.compact});

  final FiatCurrency currency;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    // The row paints its own ink; on the card's Material it would repaint the
    // card per frame.
    return Material(
      type: MaterialType.transparency,
      child: this.compact
          ? RadioListTile<String>(
              value: this.currency.code,
              toggleable: true,
              title: FiatCurrencyLabel(currency: this.currency),
              contentPadding: const EdgeInsets.only(
                left: Space.s300,
                right: Space.s400,
              ),
              // Size the tile to the row extent, so its content stays centered.
              minTileHeight: _compactCurrencyRowHeight,
            )
          : RadioListTile<String>(
              value: this.currency.code,
              toggleable: true,
              title: Text(this.currency.code),
              subtitle: Text(this.currency.name),
              visualDensity: const VisualDensity(
                vertical: VisualDensity.minimumDensity,
              ),
            ),
    );
  }
}

/// A fiat currency on one line: its code, then its name.
class FiatCurrencyLabel extends StatelessWidget {
  const FiatCurrencyLabel({super.key, required this.currency});

  final FiatCurrency currency;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      SizedBox(
        width: Space.s700,
        child: Text(
          this.currency.code,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size300,
            fontVariations: [Fonts.weightMedium],
            color: LxColors.foreground,
          ),
        ),
      ),
      Expanded(
        child: Text(
          this.currency.name,
          overflow: TextOverflow.ellipsis,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size200,
            color: LxColors.fgSecondary,
          ),
        ),
      ),
    ],
  );
}

/// Fades each edge of a vertical scrollable [child] into [color] when there is
/// more content beyond it, hinting that the content scrolls.
class _ScrollEdgeFade extends StatefulWidget {
  const _ScrollEdgeFade({required this.color, required this.child});

  final Color color;
  final Widget child;

  @override
  State<_ScrollEdgeFade> createState() => _ScrollEdgeFadeState();
}

class _ScrollEdgeFadeState extends State<_ScrollEdgeFade> {
  /// Whether more content lies above and below the viewport.
  final ValueNotifier<({bool above, bool below})> overflow = ValueNotifier((
    above: false,
    below: false,
  ));

  @override
  void dispose() {
    this.overflow.dispose();
    super.dispose();
  }

  bool onNotification(Notification notification) {
    switch (notification) {
      case ScrollNotification(depth: 0, :final metrics) ||
          ScrollMetricsNotification(depth: 0, :final metrics):
        this.overflow.value = (
          above: metrics.extentBefore > 0.0,
          below: metrics.extentAfter > 0.0,
        );
        return false;
      default:
        return false;
    }
  }

  @override
  Widget build(BuildContext context) => NotificationListener(
    onNotification: this.onNotification,
    child: ValueListenableBuilder(
      valueListenable: this.overflow,
      builder: (context, overflow, child) => Stack(
        children: [
          child!,
          if (overflow.above)
            Positioned(
              top: 0.0,
              left: 0.0,
              right: 0.0,
              child: _EdgeFade(
                edge: Alignment.topCenter,
                color: this.widget.color,
              ),
            ),
          if (overflow.below)
            Positioned(
              bottom: 0.0,
              left: 0.0,
              right: 0.0,
              child: _EdgeFade(
                edge: Alignment.bottomCenter,
                color: this.widget.color,
              ),
            ),
        ],
      ),
      // Keep the child (and its scroll position) out of rebuilds.
      child: this.widget.child,
    ),
  );
}

/// A strip that fades from [color] at [edge] to clear.
// An overlay rather than a `ShaderMask`, which would composite the whole
// scrolling list offscreen every frame.
class _EdgeFade extends StatelessWidget {
  const _EdgeFade({required this.edge, required this.color});

  final Alignment edge;
  final Color color;

  @override
  Widget build(BuildContext context) => IgnorePointer(
    child: SizedBox(
      height: Space.s600,
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: this.edge,
            end: -this.edge,
            colors: [this.color, this.color.withValues(alpha: 0.0)],
          ),
        ),
      ),
    ),
  );
}

/// The currency code for sats, which [FiatCurrencyPicker] lists first.
const String satsCode = "BTC";

/// [currencies] with [selected] first, then [_pinnedFiatCurrencies] in order,
/// then the rest by code.
List<FiatCurrency> _orderCurrencies(
  List<FiatCurrency> currencies,
  String selected,
) {
  int rank(FiatCurrency currency) {
    if (currency.code == satsCode) return -1;
    if (currency.code == selected) return 0;
    final pinned = _pinnedFiatCurrencies.indexOf(currency.code);
    return (pinned < 0) ? _pinnedFiatCurrencies.length + 1 : pinned + 1;
  }

  return List.of(currencies)..sort((a, b) {
    final byRank = rank(a).compareTo(rank(b));
    return (byRank != 0) ? byRank : a.code.compareTo(b.code);
  });
}

/// Currencies pinned to the top of the picker, below the selected one.
// The app is English-only, so most users are likely in the US, the eurozone,
// the UK, Canada, or Australia.
const List<String> _pinnedFiatCurrencies = ["USD", "EUR", "GBP", "CAD", "AUD"];

/// The height of a currency row: a [RadioListTile] with a title and a subtitle
/// at minimum density. The list is sized from it rather than measured.
const double _currencyRowHeight = 58.0;

/// The height of a compact currency row: a [RadioListTile] with a one-line
/// title.
const double _compactCurrencyRowHeight = 44.0;

/// The receipt-style separator on various confirm pages.
class ReceiptSeparator extends SizedBox {
  const ReceiptSeparator({super.key})
    : super(
        height: Space.s600,
        child: const ZigZag(
          color: LxColors.grey750,
          zigWidth: 14.0,
          strokeWidth: 1.0,
        ),
      );
}

/// A zigzag line that spans the width of its container.
///
/// zigzag -> \/\/\/\/\/\/\/
///
/// * [zigWidth] is the width of a single \/
/// * [strokeWidth] is the thickness of the line
class ZigZag extends StatelessWidget {
  const ZigZag({
    super.key,
    required this.color,
    required this.zigWidth,
    required this.strokeWidth,
  });

  final Color color;
  final double zigWidth;
  final double strokeWidth;

  @override
  Widget build(BuildContext context) {
    return CustomPaint(
      painter: ZigZagPainter(
        color: this.color,
        zigWidth: this.zigWidth,
        strokeWidth: this.strokeWidth,
      ),
      child: const Center(),
    );
  }
}

class ZigZagPainter extends CustomPainter {
  const ZigZagPainter({
    required this.color,
    required this.zigWidth,
    required this.strokeWidth,
  }) : assert(zigWidth > 0.0 && strokeWidth > 0.0);

  final Color color;
  final double zigWidth;
  final double strokeWidth;

  @override
  void paint(Canvas canvas, Size size) {
    // |                                   |
    // |   `\     /`\         /`\     /`   |  |
    // |     \   /   \  ...  /   \   /     | (3) step
    // |      \./                 \./      |  |
    // |                                   |
    // |(1)|--(2)--|    ...    |--(2)--|(1)|
    // |   |(3)|(3)|           |(3)|(3)|   |
    // |----------------(4)----------------|
    //
    // (1) margin = 0.5 * totalMargin = 0.5 * floor(size.width - zigWidth)
    // (2) zigWidth
    // (3) step = 0.5 * zigWidth
    // (4) size.width

    // The most number of whole zigs we can fit within the span.
    final numZigs = (size.width / this.zigWidth).truncate();
    final step = 0.5 * this.zigWidth;

    // The extra margin we'll have on each side of the zigzag.
    final totalMargin = size.width - (numZigs * this.zigWidth);
    final margin = 0.5 * totalMargin;

    // start coordinates
    final startX = margin;
    final startY = 0.5 * (size.height - step);

    canvas.save();
    canvas.translate(startX, startY);

    // extra little prefix bit to fill the full width
    final path = Path()..moveTo(-margin, margin);

    path.lineTo(0.0, 0.0);

    for (var idx = 0; idx < numZigs; idx += 1) {
      final x1 = (2 * idx + 1) * step;
      final y1 = step;

      final x2 = (2 * idx + 2) * step;
      const y2 = 0.0;

      path.lineTo(x1, y1);
      path.lineTo(x2, y2);
    }

    // extra little suffix bit to fill the full width
    path.relativeLineTo(margin, margin);

    final paint = Paint()
      ..color = this.color
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = this.strokeWidth;
    canvas.drawPath(path, paint);
    canvas.restore();
  }

  @override
  bool shouldRepaint(covariant ZigZagPainter oldDelegate) {
    return this.color != oldDelegate.color ||
        this.zigWidth != oldDelegate.zigWidth ||
        this.strokeWidth != oldDelegate.strokeWidth;
  }
}

/// A channel balance bar graphic. Effectively a [ProgressIndicator], but not
/// animated and avoids display artifacts at the extremes (near zero value and
/// small bar width).
class ChannelBalanceBar extends StatelessWidget {
  const ChannelBalanceBar({
    super.key,
    required this.color,
    required this.backgroundColor,
    required this.value,
    this.height = Space.s300,
  });

  const ChannelBalanceBar.usable({
    super.key,
    required this.value,
    this.height = Space.s300,
  }) : color = LxColors.moneyGoUp,
       backgroundColor = LxColors.moneyGoUpSecondary;

  const ChannelBalanceBar.pending({
    super.key,
    required this.value,
    this.height = Space.s300,
  }) : color = LxColors.grey800,
       backgroundColor = LxColors.grey850;

  final Color color;
  final Color backgroundColor;
  final double value;
  final double height;

  @override
  Widget build(BuildContext context) {
    return CustomPaint(
      painter: ChannelBalanceBarPainter(
        color: this.color,
        backgroundColor: this.backgroundColor,
        value: this.value,
      ),
      child: ConstrainedBox(
        constraints: BoxConstraints(
          // exactly `height`
          minHeight: this.height,
          maxHeight: this.height,
          // also ensure the bar isn't so small that it clips
          minWidth: this.height,
        ),
      ),
    );
  }
}

///               size
/// |---------------------------------|
///      size * value
/// |---------------------|
///  _________________________________
/// (_/_/_/_/_/_/_/_/_/_/_)___________) | height
class ChannelBalanceBarPainter extends CustomPainter {
  const ChannelBalanceBarPainter({
    super.repaint,
    required this.color,
    required this.backgroundColor,
    required this.value,
  });

  final Color color;
  final Color backgroundColor;
  final double value;

  @override
  void paint(Canvas canvas, Size size) {
    // just clamp the value in [0, 1] so it always displays properly
    final value = clampDouble(this.value, 0.0, 1.0);
    // the bar should be centered in the box
    final r = 0.5 * size.height;

    // The rounded stroke caps are drawn _past_ the line extent, so we need to
    // draw the line inside smaller bounds so the rounded caps don't get cut off

    // Draw the background bar across the whole box.
    final pathBg = Path()..moveTo(r, r);
    pathBg.lineTo(max(r, size.width - r), r);
    final paintBg = Paint()
      ..color = this.backgroundColor
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = size.height;
    canvas.drawPath(pathBg, paintBg);

    // Draw the foreground bar on-top, across the active section.
    // Note: this is technically wrong for colors with transparency, but we
    // don't need that atm, so we can keep it simple.
    final pathFg = Path()..moveTo(r, r);
    pathFg.lineTo(max(r, (size.width * value) - r), r);
    final paintFg = Paint()
      ..color = this.color
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = size.height;
    canvas.drawPath(pathFg, paintFg);
  }

  @override
  bool shouldRepaint(covariant ChannelBalanceBarPainter oldDelegate) {
    return this.color != oldDelegate.color ||
        this.backgroundColor != oldDelegate.backgroundColor ||
        this.value != oldDelegate.value;
  }
}

/// Carousel indicators + next/prev button combo
///
/// ```
/// <      * * --      >
/// ```
///
/// Supports showing an optional "auto-advance" progress indicator around the
/// "next" button, using [autoAdvanceProgressAnimation] and
/// [showAutoAdvanceProgress] signals.
class CarouselIndicatorsAndButtons extends StatelessWidget {
  const CarouselIndicatorsAndButtons({
    super.key,
    required this.numPages,
    required this.selectedPageIndex,
    this.onTapPrev,
    this.onTapNext,
    this.showAutoAdvanceProgress,
    this.autoAdvanceProgressAnimation,
    this.arrowColor = LxColors.clearB400,
    this.arrowDisabledOpacity = 0.0,
    this.autoAdvanceProgressBackgroundColor = LxColors.clearB100,
    this.autoAdvanceProgressColor = LxColors.clearB300,
    this.indicatorActiveColor = LxColors.clearB600,
    this.indicatorInactiveColor = LxColors.clearB200,
  });

  final int numPages;
  final ValueListenable<int> selectedPageIndex;

  final VoidCallback? onTapPrev;
  final VoidCallback? onTapNext;
  final ValueListenable<bool>? showAutoAdvanceProgress;
  final Animation<double>? autoAdvanceProgressAnimation;

  final Color arrowColor;
  final double arrowDisabledOpacity;
  final Color autoAdvanceProgressBackgroundColor;
  final Color? autoAdvanceProgressColor;
  final Color indicatorActiveColor;
  final Color indicatorInactiveColor;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        // < : prev page
        ValueListenableBuilder(
          valueListenable: this.selectedPageIndex,
          builder: (_context, idx, _child) {
            final isEnabled = idx > 0;
            return AnimatedOpacity(
              opacity: (isEnabled) ? 1.0 : this.arrowDisabledOpacity,
              duration: const Duration(milliseconds: 150),
              child: IconButton(
                onPressed: (isEnabled) ? this.onTapPrev : null,
                // left-shift the icon a bit to center it visually
                icon: Padding(
                  padding: EdgeInsets.only(right: 2.0),
                  child: const Icon(LxIcons.backSecondary),
                ),
                color: this.arrowColor,
                disabledColor: this.arrowColor,
              ),
            );
          },
        ),

        // page indicator
        CarouselIndicators(
          numPages: this.numPages,
          selectedPageIndex: this.selectedPageIndex,
          activeColor: this.indicatorActiveColor,
          inactiveColor: this.indicatorInactiveColor,
        ),

        // > : next page
        ValueListenableBuilder(
          valueListenable: this.selectedPageIndex,
          builder: (_context, idx, _child) {
            final isEnabled = idx < this.numPages - 1;

            // ">" next arrow button
            final nextButton = IconButton(
              onPressed: (isEnabled) ? this.onTapNext : null,
              // right-shift the icon a bit to center it visually
              icon: Padding(
                padding: EdgeInsets.only(left: 2.0),
                child: const Icon(LxIcons.nextSecondary),
              ),
              color: this.arrowColor,
              disabledColor: this.arrowColor,
            );

            final autoAdvanceProgressAnimation =
                this.autoAdvanceProgressAnimation;
            final showAutoAdvanceProgress = this.showAutoAdvanceProgress;

            final child =
                (autoAdvanceProgressAnimation == null ||
                    showAutoAdvanceProgress == null)
                ? nextButton
                : Stack(
                    alignment: Alignment.center,
                    children: [
                      // If this is enabled, show a circular progress indicator
                      // around the next button, showing how long until
                      // next auto-advance.
                      ValueListenableBuilder(
                        valueListenable: showAutoAdvanceProgress,
                        builder: (_context, showAutoAdvanceProgress, _child) =>
                            IgnorePointer(
                              child: AnimatedOpacity(
                                opacity: (isEnabled && showAutoAdvanceProgress)
                                    ? 1.0
                                    : 0.0,
                                duration: const Duration(milliseconds: 150),
                                curve: Curves.easeOut,
                                child: SizedBox(
                                  width: Space.s500,
                                  height: Space.s500,
                                  child: AnimatedBuilder(
                                    animation: autoAdvanceProgressAnimation,
                                    builder: (_context, _child) =>
                                        CircularProgressIndicator(
                                          value: clampDouble(
                                            autoAdvanceProgressAnimation.value,
                                            0.0,
                                            1.0,
                                          ),
                                          strokeWidth: 2.5,
                                          color:
                                              this.autoAdvanceProgressColor ??
                                              this.arrowColor,
                                          backgroundColor: this
                                              .autoAdvanceProgressBackgroundColor,
                                        ),
                                  ),
                                ),
                              ),
                            ),
                      ),

                      nextButton,
                    ],
                  );

            return AnimatedOpacity(
              opacity: (isEnabled) ? 1.0 : this.arrowDisabledOpacity,
              duration: const Duration(milliseconds: 150),
              child: child,
            );
          },
        ),
      ],
    );
  }
}

/// Visual carousel indicator dots for displaying (1) the current selected page
/// index in a carousel, and (2) the number of pages in the carousel.
///
/// Ex: If there are 3 pages in a carousel, and we're currently on the middle
///     page, the indicators will look like:
///
///     * -- *
class CarouselIndicators extends StatelessWidget {
  const CarouselIndicators({
    super.key,
    required this.selectedPageIndex,
    required this.numPages,
    this.activeColor = LxColors.clearB600,
    this.inactiveColor = LxColors.clearB200,
  });

  final int numPages;
  final ValueListenable<int> selectedPageIndex;
  final Color activeColor;
  final Color inactiveColor;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: List<Widget>.generate(
        this.numPages,
        (index) => CarouselIndicator(
          index: index,
          selectedPageIndex: this.selectedPageIndex,
          activeColor: this.activeColor,
          inactiveColor: this.inactiveColor,
        ),
      ),
    );
  }
}

class CarouselIndicator extends StatelessWidget {
  const CarouselIndicator({
    super.key,
    required this.index,
    required this.selectedPageIndex,
    required this.activeColor,
    required this.inactiveColor,
  });

  final int index;
  final ValueListenable<int> selectedPageIndex;
  final Color activeColor;
  final Color inactiveColor;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: Space.s100),
      child: ValueListenableBuilder(
        valueListenable: this.selectedPageIndex,
        builder: (context, selectedPageIndex, child) {
          final isActive = selectedPageIndex == this.index;

          return AnimatedContainer(
            duration: const Duration(milliseconds: 250),
            height: 6.0,
            width: isActive ? 20 : 6,
            decoration: BoxDecoration(
              color: isActive ? this.activeColor : this.inactiveColor,
              borderRadius: const BorderRadius.all(Radius.circular(12)),
            ),
          );
        },
      ),
    );
  }
}

/// The little colored bar at the very top of a bottom sheet.
class SheetDragHandle extends StatelessWidget {
  const SheetDragHandle({super.key, this.color = LxColors.grey725});

  final Color color;

  @override
  Widget build(BuildContext context) => Center(
    child: Container(
      margin: const EdgeInsets.only(top: Space.s200),
      width: Space.s800,
      height: 4,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: this.color,
        borderRadius: BorderRadius.circular(2),
      ),
    ),
  );
}

typedef ErrorDialogBuilder<E> = Widget Function(BuildContext context, E err);

/// Show a [LoadingSpinnerModal] while an async [Future] is pending. When it
/// resolves, optionally construct an error dialog from the error and show it
/// as another modal.
///
/// Returns [null] if the user canceled (gesture/HW back) during the loading,
/// otherwise returns the [Future] output. If [barrierDismissible] is true,
/// also allow the user to cancel by tapping outside the spinner.
Future<Result<T, E>?> showModalAsyncFlow<T, E>({
  required BuildContext context,
  required Future<Result<T, E>> future,
  ErrorDialogBuilder<E>? errorBuilder,
  bool barrierDismissible = false,
}) async {
  final Result<T, E>? result = await showDialog(
    context: context,
    barrierDismissible: barrierDismissible,
    builder: (_context) => FutureBuilder(
      future: future,
      builder: (context, result) {
        if (result.hasData || result.hasError) {
          unawaited(Navigator.of(context).maybePop(result.data));
        }
        return const LoadingSpinnerModal();
      },
    ),
  );

  // Canceled
  if (!context.mounted) return null;

  // If there was an error, show an error dialog
  if (errorBuilder != null) {
    if (result case Err(:final err)) {
      final _ = await showDialog(
        context: context,
        builder: (context) => errorBuilder(context, err),
      );
      if (!context.mounted) return null;
    }
  }

  return result;
}

/// An error title and message. Used with [ErrorMessageSection].
final class ErrorMessage {
  const ErrorMessage({this.title, this.message})
    : assert(title != null || message != null);

  final String? title;
  final String? message;

  /// Concat the error title and message together, separated by a newline.
  @override
  String toString() {
    final title = this.title;
    final message = this.message;

    if (title != null && message == null) return title;
    if (title == null && message != null) return message;

    return "$title\n$message";
  }

  @override
  int get hashCode => this.title.hashCode ^ this.message.hashCode;
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == this.runtimeType &&
            other is ErrorMessage &&
            (identical(other.title, this.title) || other.title == this.title) &&
            (identical(other.message, this.message) ||
                other.message == this.message));
  }
}

/// A white card that fades-in error details when the [errorMessage] is set.
///
/// The card is interactive:
/// 1. If the error message is too long, we'll truncate it but allow the user
///    to tap-to-expand.
/// 2. The user can also long-press the card to copy the full error message to
///    their clipboard.
// TODO(phlip9): handle structured errors
// TODO(phlip9): slide up/down animation
class ErrorMessageSection extends StatefulWidget {
  const ErrorMessageSection(
    this.errorMessage, {
    super.key,
    this.other,
    this.bodyPadding = Space.s300,
  });

  /// The error message to display, or `null` if there's no error.
  final ErrorMessage? errorMessage;

  /// An optional widget to display when there's no error.
  final Widget? other;

  /// Horizontal padding between the text and the card edge.
  final double bodyPadding;

  @override
  State<ErrorMessageSection> createState() => _ErrorMessageSectionState();
}

class _ErrorMessageSectionState extends State<ErrorMessageSection> {
  final ValueNotifier<bool> isExpanded = ValueNotifier(false);

  @override
  void dispose() {
    this.isExpanded.dispose();
    super.dispose();
  }

  @override
  void didUpdateWidget(covariant ErrorMessageSection oldWidget) {
    super.didUpdateWidget(oldWidget);

    // Reset isExpanded when the error message gets reset.
    if (this.widget.errorMessage == null ||
        this.widget.errorMessage != oldWidget.errorMessage) {
      this.isExpanded.value = false;
    }
  }

  /// Toggle whether the error section is expanded or collapsed.
  void toggleExpanded() {
    this.isExpanded.value = !this.isExpanded.value;
  }

  /// Copy the combined error title and message to the clipboard.
  void copyToClipboard() {
    final errorMessage = this.widget.errorMessage;
    if (errorMessage == null) return;

    LxClipboard.copyTextWithFeedback(this.context, errorMessage.toString());
  }

  static const int titleMaxLines = 2;
  static const TextStyle titleStyle = TextStyle(
    // color: LxColors.errorText,
    fontVariations: [Fonts.weightMedium],
    fontSize: Fonts.size200,
    height: 1.2,
    letterSpacing: -0.2,
    overflow: TextOverflow.ellipsis,
  );

  static const int messageMaxLines = 1;
  static const messageStyle = TextStyle(
    // color: LxColors.errorText,
    fontSize: Fonts.size100,
    height: 1.3,
    letterSpacing: -0.1,
    overflow: TextOverflow.ellipsis,
  );

  static bool _needsExpandable({
    required BuildContext context,
    required double maxWidth,
    required String? message,
    required String? title,
  }) {
    // infinite max width will never overflow
    if (maxWidth.isInfinite) return false;

    // check if the error message body overflows its maxLines
    if (message != null) {
      if (_doesTextOverflow(
        context: context,
        maxWidth: maxWidth,
        style: messageStyle,
        maxLines: messageMaxLines,
        text: message,
      )) {
        return true;
      }
    }

    // check if the error title overflows its maxLines
    if (title != null) {
      if (_doesTextOverflow(
        context: context,
        maxWidth: maxWidth,
        style: titleStyle,
        maxLines: titleMaxLines,
        text: title,
      )) {
        return true;
      }
    }

    return false;
  }

  static bool _doesTextOverflow({
    required BuildContext context,
    required double maxWidth,
    required TextStyle style,
    required int maxLines,
    required String text,
  }) {
    // Fast check. Doesn't handle long lines that overflow the container
    if (text.countLines() > maxLines) return true;

    // Layout text with style at this `context`
    final TextPainter textPainter = TextPainter(
      text: TextSpan(
        text: text,
        style: DefaultTextStyle.of(context).style.merge(style),
      ),
      maxLines: maxLines,
      textAlign: TextAlign.start,
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
    );
    textPainter.layout(maxWidth: maxWidth);
    final didExceedMaxLines = textPainter.didExceedMaxLines;

    // Clean up
    textPainter.dispose();

    return didExceedMaxLines;
  }

  @override
  Widget build(BuildContext context) {
    final double horizPad = this.widget.bodyPadding;
    const double vertPad = Space.s300;

    final errorMessage = this.widget.errorMessage;
    final title = errorMessage?.title;
    final message = errorMessage?.message;

    return AnimatedSwitcher(
      duration: const Duration(milliseconds: 200),
      child: (errorMessage != null)
          // white card containing error title+message
          // 1. tap to expand
          // 2. long press to copy
          ? Card.filled(
              color: LxColors.grey1000,
              margin: EdgeInsets.zero,
              clipBehavior: Clip.hardEdge,
              child: LayoutBuilder(
                builder: (context, size) {
                  // The error message section needs to be expandable if the
                  // error title or error message body are too long and overflow
                  // the card.
                  final needsExpandable = _needsExpandable(
                    context: context,
                    // account for horizontal Padding below
                    maxWidth: (size.maxWidth - (2.0 * horizPad)).clamp(
                      0.0,
                      double.infinity,
                    ),
                    message: message,
                    title: title,
                  );

                  // Make the card interactive
                  return InkWell(
                    onTap: needsExpandable ? this.toggleExpanded : null,
                    onLongPress: this.copyToClipboard,
                    child: Padding(
                      // account for v caret icon in bottom padding
                      padding: needsExpandable
                          ? EdgeInsets.fromLTRB(
                              horizPad,
                              vertPad,
                              horizPad,
                              Space.s100,
                            )
                          : EdgeInsets.symmetric(
                              horizontal: horizPad,
                              vertical: vertPad,
                            ),

                      // Outer Row(Expanded(..)) forces error card to take full
                      // horizontal space
                      child: Row(
                        mainAxisAlignment: MainAxisAlignment.start,
                        children: [
                          Expanded(
                            child: Column(
                              mainAxisAlignment: MainAxisAlignment.start,
                              mainAxisSize: MainAxisSize.min,
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                // error title
                                if (title != null)
                                  Padding(
                                    padding: (message != null)
                                        ? const EdgeInsets.only(
                                            bottom: Space.s200,
                                          )
                                        : EdgeInsets.zero,
                                    child: ValueListenableBuilder(
                                      valueListenable: this.isExpanded,
                                      builder: (_context, isExpanded, _child) =>
                                          Text(
                                            title,
                                            maxLines: (needsExpandable)
                                                ? ((isExpanded)
                                                      // null doesn't work -- then it never wraps
                                                      ? 4
                                                      : titleMaxLines)
                                                : titleMaxLines,
                                            style: titleStyle,
                                          ),
                                    ),
                                  ),

                                // not expanded: first few lines of error message body
                                //     expanded: full error message body
                                if (message != null)
                                  ValueListenableBuilder(
                                    valueListenable: this.isExpanded,
                                    builder: (_context, isExpanded, _child) => Text(
                                      message,
                                      maxLines: (needsExpandable)
                                          ? ((isExpanded)
                                                // null doesn't work -- then it never wraps
                                                ? 100
                                                : messageMaxLines)
                                          : messageMaxLines,
                                      style: messageStyle,
                                    ),
                                  ),

                                // v - expand hint. only shown if actually expandable.
                                if (needsExpandable)
                                  Center(
                                    child: Padding(
                                      padding: const EdgeInsets.only(
                                        top: Space.s100,
                                      ),
                                      child: ValueListenableBuilder(
                                        valueListenable: this.isExpanded,
                                        builder:
                                            (_context, isExpanded, _child) =>
                                                Icon(
                                                  (isExpanded)
                                                      ? LxIcons.expandUpSmall
                                                      : LxIcons.expandDownSmall,
                                                  // color: LxColors.errorText,
                                                  color: LxColors.foreground,
                                                  weight: LxIcons.weightLight,
                                                ),
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                  );
                },
              ),
            )
          : this.widget.other,
    );
  }
}

class LoadingSpinnerModal extends StatelessWidget {
  const LoadingSpinnerModal({super.key});

  @override
  Widget build(BuildContext context) =>
      const ModalCard(child: LoadingSpinner());
}

class LoadingSpinner extends StatelessWidget {
  const LoadingSpinner({super.key});

  @override
  Widget build(BuildContext context) => const SizedBox.square(
    dimension: Space.s700,
    child: CircularProgressIndicator(
      strokeWidth: 5.0,
      color: LxColors.fgSecondary,
    ),
  );
}

/// Confirms success: a checkmark draws itself above a short [label], then the
/// modal closes itself.
class SuccessCheckmarkModal extends StatefulWidget {
  const SuccessCheckmarkModal({super.key, required this.label});

  final String label;

  @override
  State<SuccessCheckmarkModal> createState() => _SuccessCheckmarkModalState();
}

class _SuccessCheckmarkModalState extends State<SuccessCheckmarkModal>
    with SingleTickerProviderStateMixin {
  late final AnimationController checkmark;
  late final Timer closeTimer;

  @override
  void dispose() {
    this.closeTimer.cancel();
    this.checkmark.dispose();
    super.dispose();
  }

  @override
  void initState() {
    super.initState();

    this.checkmark = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 500),
    )..forward();
    this.closeTimer = Timer(
      const Duration(milliseconds: 1200),
      () => Navigator.of(this.context).pop(),
    );
  }

  @override
  Widget build(BuildContext context) => ModalCard(
    child: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox.square(
          dimension: Space.s700,
          child: CustomPaint(
            painter: CheckmarkPainter(progress: this.checkmark),
          ),
        ),
        const SizedBox(height: Space.s400),
        Text(
          this.widget.label,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size300,
            fontVariations: [Fonts.weightMedium],
            color: LxColors.foreground,
          ),
        ),
      ],
    ),
  );
}

/// A small card for modals, styled by the [DialogTheme].
class ModalCard extends StatelessWidget {
  const ModalCard({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final DialogThemeData dialogTheme = DialogTheme.of(context);

    // Ideally we would use a [Dialog] here. Too bad it mandates a 280 min
    // width, which looks ugly. So we're rolling our own...
    return Center(
      child: Material(
        type: MaterialType.card,

        // Inherit properties from the [DialogTheme]
        color: dialogTheme.backgroundColor,
        shape: dialogTheme.shape,
        elevation: dialogTheme.elevation ?? 0.0,
        shadowColor: dialogTheme.shadowColor,
        surfaceTintColor: dialogTheme.surfaceTintColor,
        textStyle: dialogTheme.contentTextStyle,

        child: Padding(
          padding: const EdgeInsets.all(Space.s600),
          child: this.child,
        ),
      ),
    );
  }
}

/// A checkmark that draws itself in a filled circle as [progress] goes from 0
/// to 1.
class CheckmarkPainter extends CustomPainter {
  CheckmarkPainter({required this.progress}) : super(repaint: progress);

  final Animation<double> progress;

  static const Curve circleCurve = Interval(
    0.0,
    0.5,
    curve: Curves.easeOutBack,
  );
  static const Curve checkCurve = Interval(0.4, 1.0, curve: Curves.easeOut);

  @override
  void paint(Canvas canvas, Size size) {
    final t = this.progress.value;
    final s = size.shortestSide;
    canvas.translate((size.width - s) / 2, (size.height - s) / 2);

    // Circle
    final circlePaint = Paint()..color = LxColors.moneyGoUp;
    final radius = s / 2 * circleCurve.transform(t);
    canvas.drawCircle(Offset(s / 2, s / 2), radius, circlePaint);

    // Checkmark, drawn from its short stroke to its long stroke
    final check = Path()
      ..moveTo(0.28 * s, 0.52 * s)
      ..lineTo(0.44 * s, 0.67 * s)
      ..lineTo(0.72 * s, 0.37 * s);
    final metric = check.computeMetrics().first;
    final checkPaint = Paint()
      ..color = LxColors.background
      ..style = PaintingStyle.stroke
      ..strokeWidth = 0.08 * s
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    final length = metric.length * checkCurve.transform(t);
    canvas.drawPath(metric.extractPath(0.0, length), checkPaint);
  }

  @override
  bool shouldRepaint(covariant CheckmarkPainter oldDelegate) =>
      this.progress != oldDelegate.progress;
}

/// A filled circle with a widget inside.
class FilledCircle extends DecoratedBox {
  FilledCircle({
    super.key,
    required double size,
    required Color color,
    Widget? child,
  }) : super(
         decoration: BoxDecoration(
           color: color,
           borderRadius: BorderRadius.all(Radius.circular(0.5 * size)),
         ),
         child: SizedBox.square(dimension: size, child: child),
       );
}

/// An icon inside a filled circle.
class ListIcon extends StatelessWidget {
  const ListIcon(this.icon, {super.key, required this.background});

  const ListIcon.lightning({super.key})
    : icon = const Icon(
        LxIcons.lightning,
        size: Space.s500,
        color: LxColors.fgSecondary,
        fill: 1.0,
        weight: LxIcons.weightLight,
      ),
      background = LxColors.grey850;

  const ListIcon.bitcoin({super.key})
    : icon = const Icon(
        LxIcons.bitcoin,
        size: Space.s500,
        color: LxColors.fgSecondary,
      ),
      background = LxColors.grey850;

  factory ListIcon.byBalanceKind(BalanceKind kind) => switch (kind) {
    BalanceKind.onchain => const ListIcon.bitcoin(),
    BalanceKind.lightning => const ListIcon.lightning(),
  };

  final Widget icon;
  final Color background;

  @override
  Widget build(BuildContext context) =>
      FilledCircle(size: Space.s650, color: this.background, child: this.icon);
}

/// A dark card with a warning icon, a bold [emphasis], and a [detail].
class WarningCard extends StatelessWidget {
  const WarningCard({super.key, required this.emphasis, this.detail});

  final String emphasis;
  final String? detail;

  @override
  Widget build(BuildContext context) {
    final detail = this.detail;
    return Card.filled(
      color: LxColors.grey1000,
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.all(Space.s400),
        child: Row(
          children: [
            const Icon(
              LxIcons.warning,
              size: Fonts.size400,
              color: LxColors.warningText,
            ),
            const SizedBox(width: Space.s300),
            Expanded(
              child: Text.rich(
                TextSpan(
                  children: [
                    TextSpan(
                      text: this.emphasis,
                      style: const TextStyle(
                        fontVariations: [Fonts.weightSemiBold],
                        color: LxColors.foreground,
                      ),
                    ),

                    if (detail != null) TextSpan(text: " $detail"),
                  ],
                ),
                style: const TextStyle(
                  fontSize: Fonts.size200,
                  color: LxColors.fgSecondary,
                  height: 1.4,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A slim grey banner telling the user to approve only what they started
/// themselves. Quieter than a [WarningCard]. Tapping it opens a sheet that
/// explains phishing.
class PhishingNotice extends StatelessWidget {
  const PhishingNotice({
    super.key,
    required this.text,
    required this.steps,
    required this.conclusion,
  });

  /// Marks the words in [steps] that say whose side gets connected to whose.
  static const TextStyle emphasis = TextStyle(
    color: LxColors.foreground,
    fontVariations: [Fonts.weightMedium],
  );

  /// Sets the site in [steps] apart from the words around it.
  static const TextStyle site = TextStyle(
    color: LxColors.foreground,
    fontFeatures: [Fonts.featDisambugation, Fonts.featNoContextualAlts],
  );

  final String text;

  /// How the scam works, step by step.
  final List<TextSpan> steps;

  /// What the user should do, in bold below the [steps].
  final String conclusion;

  @override
  Widget build(BuildContext context) => Material(
    color: LxColors.grey875,
    borderRadius: BorderRadius.circular(LxRadius.r200),
    clipBehavior: Clip.antiAlias,
    child: Semantics(
      button: true,
      child: InkWell(
        onTap: () => unawaited(
          _PhishingSheet.show(
            context: context,
            steps: this.steps,
            conclusion: this.conclusion,
          ),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: Space.s300,
            vertical: Space.s200,
          ),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  this.text,
                  style: Fonts.fontUI.copyWith(
                    fontSize: Fonts.size100,
                    color: LxColors.grey450,
                    height: 1.4,
                  ),
                ),
              ),
              const SizedBox(width: Space.s200),
              const Icon(
                LxIcons.support,
                size: Fonts.size300,
                color: LxColors.grey500,
              ),
            ],
          ),
        ),
      ),
    ),
  );
}

/// A bottom sheet that explains phishing: the [steps] of the scam, then the
/// [conclusion].
class _PhishingSheet extends StatelessWidget {
  const _PhishingSheet({required this.steps, required this.conclusion});

  final List<TextSpan> steps;
  final String conclusion;

  static Future<void> show({
    required BuildContext context,
    required List<TextSpan> steps,
    required String conclusion,
  }) => showModalBottomSheet(
    backgroundColor: LxColors.background,
    // Keeps the scroll fades inside the sheet's rounded corners.
    clipBehavior: Clip.antiAlias,
    enableDrag: true,
    isScrollControlled: true,
    isDismissible: true,
    useSafeArea: true,
    context: context,
    builder: (context) => _PhishingSheet(steps: steps, conclusion: conclusion),
  );

  @override
  Widget build(BuildContext context) {
    final bodyStyle = Fonts.fontUI.copyWith(
      fontSize: Fonts.size300,
      color: LxColors.fgSecondary,
      height: 1.4,
    );

    // Icon glyphs have their own insets, so shift the heading left to align
    // the hook optically with the body text's left edge. The hook scales with
    // the text, so the shift does too.
    final hookInset = MediaQuery.textScalerOf(context).scale(Space.s100);

    return _ScrollEdgeFade(
      color: LxColors.background,
      child: SingleChildScrollView(
        padding: const EdgeInsets.only(
          left: Space.s600,
          right: Space.s600,
          bottom: Space.s600,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const SheetDragHandle(),
            Padding(
              padding: const EdgeInsets.only(
                top: Space.s600,
                bottom: Space.s500,
              ),
              child: Transform.translate(
                offset: Offset(-hookInset, 0),
                child: const Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(
                      LxIcons.phishing,
                      size: Fonts.size600,
                      color: LxColors.foreground,
                      applyTextScaling: true,
                    ),
                    SizedBox(width: Space.s100),
                    Flexible(
                      child: HeadingText(
                        text: "Don't get phished",
                        padding: EdgeInsets.zero,
                      ),
                    ),
                  ],
                ),
              ),
            ),
            _NumberedSteps(steps: this.steps, style: bodyStyle),
            const SizedBox(height: Space.s500),
            Text(
              this.conclusion,
              style: bodyStyle.copyWith(
                color: LxColors.foreground,
                fontVariations: [Fonts.weightSemiBold],
              ),
            ),
            const SizedBox(height: Space.s600),
            SizedBox(
              width: double.infinity,
              child: LxFilledButton(
                label: const Text("Got it"),
                onTap: () => Navigator.of(context).pop(),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A numbered list whose wrapped lines align with the text, not the number.
class _NumberedSteps extends StatelessWidget {
  const _NumberedSteps({required this.steps, required this.style});

  final List<TextSpan> steps;
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    final numberWidth = MediaQuery.textScalerOf(context).scale(Space.s500);
    final numberStyle = this.style.copyWith(
      color: LxColors.fgTertiary,
      fontFeatures: const [Fonts.featTabularNumbers],
    );

    return Column(
      children: [
        for (final (index, step) in this.steps.indexed) ...[
          if (index > 0) const SizedBox(height: Space.s300),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              SizedBox(
                width: numberWidth,
                child: Text("${index + 1}.", style: numberStyle),
              ),
              Expanded(child: Text.rich(step, style: this.style)),
            ],
          ),
        ],
      ],
    );
  }
}

/// A [Column] of [InfoRow]s, surrounded by a white rounded card. Includes
/// optional header text above the card.
class InfoCard extends StatelessWidget {
  const InfoCard({
    super.key,
    required this.children,
    this.header,
    this.description,
    this.bodyPadding = Space.s300,
    this.color = LxColors.grey1000,
  });

  final Widget? header;
  final List<Widget> children;
  final double bodyPadding;
  final Widget? description;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final header = this.header;
    final description = this.description;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: Space.s200),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (header != null)
            Padding(
              padding: EdgeInsets.only(
                left: this.bodyPadding,
                bottom: Space.s200,
                right: this.bodyPadding,
              ),
              child: DefaultTextStyle(
                style: const TextStyle(
                  color: LxColors.fgTertiary,
                  fontSize: Fonts.size200,
                ),
                child: header,
              ),
            ),
          _InfoCard(color: this.color, children: this.children),
          if (description != null)
            Padding(
              padding: EdgeInsets.only(
                top: Space.s200,
                left: this.bodyPadding,
                right: this.bodyPadding,
              ),
              child: DefaultTextStyle(
                style: const TextStyle(
                  color: LxColors.fgTertiary,
                  fontSize: Fonts.size200,
                  fontVariations: [Fonts.weightNormal],
                ),
                child: description,
              ),
            ),
        ],
      ),
    );
  }
}

/// One requested capability.
typedef AccessItem = ({
  IconData icon,
  Widget title,
  Widget description,
  AccessKind kind,
});

enum AccessKind {
  scope,
  permissions,

  /// A scope the user can't grant.
  error,
}

/// An [AccessItem] row inside the access [InfoCard]. Tapping toggles the
/// description, unless [onTap] is null.
class AccessRow extends StatelessWidget {
  const AccessRow({
    super.key,
    required this.item,
    required this.expanded,
    required this.onTap,
  });

  final AccessItem item;
  final bool expanded;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => InkWell(
    onTap: this.onTap,
    child: Padding(
      // Icon glyphs have their own insets, so trim the side padding to
      // align them optically with the card's text edges.
      padding: const EdgeInsets.fromLTRB(
        Space.s400 - 3.0,
        Space.s200,
        Space.s300,
        Space.s200,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              // Matches the title's weight and color, or red for an error.
              Icon(
                this.item.icon,
                size: Fonts.size400,
                color: (this.item.kind == AccessKind.error)
                    ? LxColors.errorText
                    : LxColors.foreground,
                weight: LxIcons.weightMedium,
                grade: LxIcons.gradeNormal,
              ),
              const SizedBox(width: Space.s200),
              Expanded(
                child: DefaultTextStyle.merge(
                  style: const TextStyle(
                    fontSize: Fonts.size300,
                    fontVariations: [Fonts.weightMedium],
                    color: LxColors.foreground,
                    height: 1.25,
                  ),
                  child: this.item.title,
                ),
              ),
              if (this.onTap != null) ...[
                const SizedBox(width: Space.s200),
                AnimatedRotation(
                  turns: this.expanded ? 0.25 : 0.0,
                  duration: const Duration(milliseconds: 150),
                  child: const Icon(
                    LxIcons.nextSecondary,
                    size: Fonts.size400,
                    color: LxColors.grey650,
                  ),
                ),
              ],
            ],
          ),
          AnimatedSize(
            duration: const Duration(milliseconds: 150),
            curve: Curves.easeOut,
            alignment: Alignment.topLeft,
            child: this.expanded
                ? Padding(
                    // Align with the title, past the icon and its gap.
                    padding: const EdgeInsets.only(
                      top: Space.s100,
                      left: Fonts.size400 + Space.s200,
                    ),
                    child: DefaultTextStyle.merge(
                      style: const TextStyle(
                        fontSize: Fonts.size200,
                        color: LxColors.grey550,
                        height: 1.3,
                      ),
                      child: this.item.description,
                    ),
                  )
                : const SizedBox(width: double.infinity),
          ),
        ],
      ),
    ),
  );
}

/// Inner [InfoCard]
class _InfoCard extends StatelessWidget {
  const _InfoCard({required this.color, required this.children});

  final Color color;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    return Card(
      clipBehavior: Clip.hardEdge,
      color: this.color,
      elevation: 0.0,
      margin: const EdgeInsets.all(0),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: Space.s300 / 2),
        child: Column(children: this.children),
      ),
    );
  }
}

/// A clickable [Row] as button that goes inside a [InfoCard].
class InfoRowButton extends StatelessWidget {
  const InfoRowButton({
    super.key,
    required this.onTap,
    required this.label,
    this.trailingIcon,
  });

  final VoidCallback? onTap;
  final Widget label;
  final Widget? trailingIcon;

  @override
  Widget build(BuildContext context) {
    final bool isDisabled = (this.onTap == null);
    final Color color = (!isDisabled)
        ? LxColors.fgSecondary
        : LxColors.fgTertiary;
    final Widget trailingIcon =
        this.trailingIcon ??
        Icon(LxIcons.next, size: Fonts.size100, color: color);

    return InkWell(
      onTap: this.onTap,
      child: Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          const Expanded(child: SizedBox()),
          Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: Space.s450,
              vertical: Space.s200,
            ),
            child: DefaultTextStyle(
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size200,
                color: color,
                fontVariations: [Fonts.weightNormal],
              ),
              child: this.label,
            ),
          ),
          Expanded(
            child: Align(
              alignment: Alignment.centerRight,
              child: Padding(
                padding: const EdgeInsets.only(right: Space.s300),
                child: trailingIcon,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// A [Row] inside an [InfoCard].
class InfoRow extends StatelessWidget {
  const InfoRow({
    super.key,
    required this.label,
    required this.value,
    this.linkTarget,
    this.bodyPadding = Space.s300,
  });

  /// The row label
  final String label;

  /// The row display value
  final String value;

  /// If set, tapping on the row will open this link.
  final String? linkTarget;

  /// Horizontal padding between the row and the card edge.
  final double bodyPadding;

  static const TextStyle labelStyle = TextStyle(
    color: LxColors.grey550,
    fontSize: Fonts.size200,
    height: 1.2,
  );

  static const TextStyle valueStyle = TextStyle(
    color: LxColors.fgSecondary,
    fontSize: Fonts.size200,
    height: 1.2,
    fontFeatures: [Fonts.featDisambugation, Fonts.featNoContextualAlts],
    decorationColor: LxColors.grey500,
  );

  @override
  Widget build(BuildContext context) {
    final isMobile = Platform.isAndroid || Platform.isIOS;

    // Mobile: we'll make the text copy-on-tap
    // Desktop: we'll make the text selectable

    final linkTarget = this.linkTarget;
    final valueText = (isMobile || linkTarget != null)
        ? Text(
            this.value,
            style: (linkTarget != null)
                ? valueStyle.copyWith(decoration: TextDecoration.underline)
                : valueStyle,
          )
        : SelectableText(this.value, style: valueStyle);

    final row = Padding(
      padding: EdgeInsets.symmetric(
        horizontal: this.bodyPadding,
        vertical: Space.s300 / 2,
      ),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.spaceBetween,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // Label
          ConstrainedBox(
            constraints: const BoxConstraints.tightFor(width: Space.s925),
            child: Text(this.label, style: labelStyle),
          ),
          const SizedBox(width: Space.s400),

          // Value
          Expanded(child: valueText),

          // Link icon (if linkTarget)
          if (linkTarget != null)
            Padding(
              padding: EdgeInsets.only(left: this.bodyPadding / 2, right: 2.0),
              child: const Icon(
                LxIcons.openLink,
                size: Fonts.size200,
                color: LxColors.fgSecondary,
              ),
            ),
        ],
      ),
    );

    /// On mobile, user taps/holds the row => copy to clipboard.
    /// HACK: we'll copy only the first line, since that's where the primary
    /// content usually is. We should really have different content types here
    /// that self-determine how they should be copied.
    void copyValue() {
      if (this.value.isEmpty || this.value == " ") return;
      final toCopy = this.value.split('\n').first;
      unawaited(LxClipboard.copyTextWithFeedback(context, toCopy));
    }

    Future<void> onTap() async {
      // Try to open link if row has one, else fallback to copy
      if (linkTarget != null) {
        final result = await url.open(linkTarget);
        if (result.ok ?? false) {
          return;
        }
      }

      copyValue();
    }

    final maybeCopyOnTapRow = (isMobile)
        ? InkWell(onTap: onTap, onLongPress: copyValue, child: row)
        : row;

    return maybeCopyOnTapRow;
  }
}

/// An [InfoRow] with an edit icon, whose value can be any widget.
class EditableInfoRow extends StatelessWidget {
  const EditableInfoRow({
    super.key,
    required this.label,
    required this.child,
    this.onTap,
    this.bodyPadding = Space.s300,
  });

  final String label;
  final Widget child;
  final VoidCallback? onTap;

  /// Horizontal padding between the row and the card edge.
  final double bodyPadding;

  @override
  Widget build(BuildContext context) => InkWell(
    onTap: this.onTap,
    child: Padding(
      padding: EdgeInsets.symmetric(
        horizontal: this.bodyPadding,
        vertical: Space.s300 / 2,
      ),
      child: Row(
        children: [
          SizedBox(
            width: Space.s925,
            child: Text(this.label, style: InfoRow.labelStyle),
          ),
          const SizedBox(width: Space.s400),
          Expanded(
            child: DefaultTextStyle.merge(
              style: InfoRow.valueStyle,
              child: this.child,
            ),
          ),
          const Icon(
            LxIcons.edit,
            size: Fonts.size300,
            color: LxColors.grey650,
          ),
        ],
      ),
    ),
  );
}

class MultiTapDetector extends StatefulWidget {
  const MultiTapDetector({
    super.key,
    required this.child,
    required this.onMultiTapDetected,
    this.tapCount = 3,
    this.timeout = const Duration(seconds: 1),
  });

  final Widget child;
  final VoidCallback onMultiTapDetected;
  final int tapCount;
  final Duration timeout;

  @override
  State<MultiTapDetector> createState() => _MultiTapDetectorState();
}

class _MultiTapDetectorState extends State<MultiTapDetector> {
  int _count = 0;
  Timer? _timer;

  void onTap() {
    this._count++;
    this._timer?.cancel();

    if (this._count == this.widget.tapCount) {
      this._count = 0;
      this.widget.onMultiTapDetected();
    } else {
      this._timer = Timer(this.widget.timeout, () => this._count = 0);
    }
  }

  @override
  void dispose() {
    this._timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return GestureDetector(onTap: this.onTap, child: this.widget.child);
  }
}

/// A rounded card the displays all 24 words of a seed phrase in two columns.
class SeedWordsCard extends StatelessWidget {
  const SeedWordsCard({super.key, required this.seedWords})
    : assert(seedWords.length == 24),
      _onRemove = null;

  const SeedWordsCard.removable({
    super.key,
    required this.seedWords,
    required onRemove,
  }) : _onRemove = onRemove;

  final List<String> seedWords;
  final VoidCallback? _onRemove;

  Widget _seedWord(int index) {
    final word = index < this.seedWords.length ? this.seedWords[index] : "";
    final isLast = index == this.seedWords.length - 1;
    if (isLast && this._onRemove != null) {
      return SeedWord.removable(
        index: index,
        word: word,
        onRemove: this._onRemove,
      );
    }
    return SeedWord(index: index, word: word);
  }

  @override
  Widget build(BuildContext context) {
    const double spaceWordGroup = Space.s200;

    return Container(
      padding: const EdgeInsets.fromLTRB(
        // less right-padding to visually center contents
        Space.s400,
        Space.s450,
        Space.s100,
        Space.s450,
      ),
      decoration: BoxDecoration(
        color: LxColors.grey1000,
        borderRadius: BorderRadius.circular(LxRadius.r300),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.end,
        crossAxisAlignment: CrossAxisAlignment.center,
        // Layout the words in two columns, with regular spacing between each
        // group of three words.
        children: [
          // words column 1-12
          Column(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.end,
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              for (int i = 0; i < 3; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 3; i < 6; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 6; i < 9; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 9; i < 12; i++) this._seedWord(i),
            ],
          ),

          // words column 13-24
          Column(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.start,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              for (int i = 12; i < 15; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 15; i < 18; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 18; i < 21; i++) this._seedWord(i),
              const SizedBox(height: spaceWordGroup),
              for (int i = 21; i < 24; i++) this._seedWord(i),
            ],
          ),
        ],
      ),
    );
  }
}

/// A single "{idx}. {word}" line in a SeedWordCard.
class SeedWord extends StatelessWidget {
  const SeedWord({super.key, required this.index, required this.word})
    : _onRemove = null;

  const SeedWord.removable({
    super.key,
    required this.index,
    required this.word,
    required VoidCallback onRemove,
  }) : _onRemove = onRemove;

  final int index;
  final String word;
  final VoidCallback? _onRemove;

  static const _indexStyle = TextStyle(
    fontSize: Fonts.size200,
    color: LxColors.fgSecondary,
    fontFeatures: [Fonts.featTabularNumbers],
    fontVariations: [Fonts.weightLight],
  );

  static const _wordStyle = TextStyle(
    fontSize: Fonts.size300,
    fontVariations: [Fonts.weightSemiBold],
  );

  @override
  Widget build(BuildContext context) {
    // Following is an estimation of what's the max word width in our alphabet.
    // We assume that the word is a bip39 from English language. The longest word
    // is "tomorrow" with 8 chracters plus the icon. Then we assume that a chracter
    // in pixels is 0.7 times the font size.
    final calculatedMinWidth = _wordStyle.fontSize! * 9 * 0.7;
    final word = this.word.isNotEmpty ? this.word : " ";
    return ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: Space.s500),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          SizedBox(
            width: Space.s500,
            child: Text(
              "${this.index + 1}.",
              textAlign: TextAlign.right,
              style: _indexStyle,
            ),
          ),
          const SizedBox(width: Space.s200),

          ConstrainedBox(
            constraints: BoxConstraints(minWidth: calculatedMinWidth),
            child: GestureDetector(
              onTap: this._onRemove,
              child: Row(
                children: [
                  Text(word, textAlign: TextAlign.left, style: _wordStyle),
                  if (this._onRemove != null)
                    const Padding(
                      padding: EdgeInsets.only(left: Space.s100),
                      child: Icon(
                        LxIcons.close,
                        size: Fonts.size200,
                        color: LxColors.fgSecondary,
                      ),
                    ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

// --- Payment QR Card ---

/// A card displaying a payment QR code with optional amount display.
///
/// Used by both the receive page and initial deposit flow for consistent
/// QR code presentation.
class PaymentQrCard extends StatelessWidget {
  const PaymentQrCard({
    super.key,
    required this.uri,
    required this.code,
    required this.onCopy,
    required this.fiatRate,
    this.amountSats,
    this.description,
    this.onEdit,
  });

  /// The URI to encode in the QR code, or null while loading.
  final String? uri;

  /// The raw code (address or invoice) to display, or null while loading.
  final String? code;

  /// Callback when copy button is tapped.
  final VoidCallback onCopy;

  /// Fiat rate for displaying fiat equivalent.
  final ValueListenable<FiatRate?> fiatRate;

  /// Optional amount in satoshis. If provided, displays below the QR code.
  final int? amountSats;

  /// Optional description to display below the amount.
  final String? description;

  /// Optional edit callback. If provided, shows Edit button.
  final VoidCallback? onEdit;

  @override
  Widget build(BuildContext context) {
    final uri = this.uri;
    final code = this.code;
    final amountSats = this.amountSats;
    final description = this.description;
    final onEdit = this.onEdit;

    // Format amount if provided
    final amountStr = amountSats != null
        ? currency_format.formatSatsAmount(amountSats)
        : null;

    // Show edit button when amount/description are missing.
    final showSetAmountButton =
        onEdit != null && amountStr == null && description == null;

    // Show amount/description section if QR is loaded and amount or description
    // is present.
    final showAmountSection =
        uri != null && (amountStr != null || description != null);

    // Show spacer if neither edit button nor amount section is shown.
    final showSpacer = !showSetAmountButton && !showAmountSection;

    return Container(
      decoration: BoxDecoration(
        color: LxColors.grey1000,
        borderRadius: BorderRadius.circular(LxRadius.r300),
      ),
      padding: const EdgeInsets.fromLTRB(
        Space.s450,
        Space.s200,
        Space.s450,
        Space.s200,
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // Code display with copy button
          _PaymentQrCardCodeRow(code: code, onCopy: this.onCopy),

          const SizedBox(height: Space.s100),

          // QR code
          LayoutBuilder(
            builder: (context, constraints) {
              final double dim = constraints.maxWidth;
              final key = ValueKey(uri ?? "");
              return AnimatedSwitcher(
                duration: const Duration(milliseconds: 250),
                child: (uri != null)
                    ? Container(
                        decoration: BoxDecoration(
                          borderRadius: BorderRadius.circular(6.0),
                        ),
                        clipBehavior: Clip.antiAlias,
                        child: InteractiveQrImage(
                          key: key,
                          value: uri,
                          dimension: dim,
                        ),
                      )
                    : FilledPlaceholder(
                        key: key,
                        width: dim,
                        height: dim,
                        color: LxColors.background,
                        borderRadius: 6.0,
                        child: const Center(
                          child: SizedBox.square(
                            dimension: Fonts.size800,
                            child: CircularProgressIndicator(
                              strokeWidth: 3.0,
                              color: LxColors.clearB200,
                            ),
                          ),
                        ),
                      ),
              );
            },
          ),

          // "Edit amount or description" button (when no amount/description)
          if (showSetAmountButton)
            Padding(
              padding: const EdgeInsets.only(
                top: Space.s100,
                bottom: Space.s100,
              ),
              child: _PaymentQrCardEditButton(onEdit: onEdit, isCompact: true),
            ),

          // Spacer when neither edit button nor amount section is shown
          if (showSpacer) const SizedBox(height: Space.s300),

          // Amount/description section (only shown when QR is loaded)
          if (showAmountSection) ...[
            const SizedBox(height: Space.s400),

            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // Amount and/or description
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.start,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      // Amount
                      if (amountStr != null)
                        Padding(
                          padding: const EdgeInsets.only(bottom: Space.s100),
                          child: Text(
                            amountStr,
                            style: const TextStyle(
                              fontSize: Fonts.size600,
                              letterSpacing: -0.5,
                              fontVariations: [Fonts.weightMedium],
                              height: 1.0,
                            ),
                          ),
                        ),

                      // Fiat amount
                      if (amountSats != null)
                        _PaymentQrCardFiatAmount(
                          amountSats: amountSats,
                          fiatRate: this.fiatRate,
                        ),

                      if (amountStr != null && description != null)
                        const SizedBox(height: Space.s300),

                      // Description
                      if (description != null)
                        Text(
                          description,
                          style: const TextStyle(
                            color: LxColors.foreground,
                            fontSize: Fonts.size200,
                            height: 1.25,
                            letterSpacing: -0.25,
                          ),
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                        ),

                      const SizedBox(height: Space.s300),
                    ],
                  ),
                ),

                // Edit button (when amount/description present)
                if (onEdit != null)
                  Transform.translate(
                    offset: amountStr != null
                        ? const Offset(Space.s200, -Space.s200)
                        : const Offset(Space.s200, -Space.s300),
                    child: _PaymentQrCardEditButton(onEdit: onEdit),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

/// Fiat amount display for [PaymentQrCard].
class _PaymentQrCardFiatAmount extends StatelessWidget {
  const _PaymentQrCardFiatAmount({
    required this.amountSats,
    required this.fiatRate,
  });

  final int amountSats;
  final ValueListenable<FiatRate?> fiatRate;

  @override
  Widget build(BuildContext context) {
    const fontSize = Fonts.size400;
    const style = TextStyle(
      color: LxColors.fgTertiary,
      fontSize: fontSize,
      letterSpacing: -0.25,
      height: 1.0,
    );

    return ValueListenableBuilder<FiatRate?>(
      valueListenable: this.fiatRate,
      builder: (context, fiatRate, child) {
        if (fiatRate == null) {
          return const FilledTextPlaceholder(
            width: Space.s900,
            color: LxColors.background,
            style: style,
          );
        }
        final fiatAmount =
            currency_format.satsToBtc(this.amountSats) * fiatRate.rate;
        final fiatAmountStr = currency_format.formatFiat(
          fiatAmount,
          fiatRate.fiat,
        );
        return Text("≈ $fiatAmountStr", style: style);
      },
    );
  }
}

/// Edit button for [PaymentQrCard].
class _PaymentQrCardEditButton extends StatelessWidget {
  const _PaymentQrCardEditButton({
    required this.onEdit,
    this.isCompact = false,
  });

  final VoidCallback onEdit;
  final bool isCompact;

  @override
  Widget build(BuildContext context) {
    if (this.isCompact) {
      // "Edit amount or description" full-width button
      return Row(
        mainAxisSize: MainAxisSize.max,
        mainAxisAlignment: MainAxisAlignment.start,
        children: [
          Expanded(
            child: TextButton.icon(
              onPressed: this.onEdit,
              style: const ButtonStyle(
                padding: WidgetStatePropertyAll(EdgeInsets.zero),
                visualDensity: VisualDensity(horizontal: -3.0, vertical: -3.0),
              ),
              label: const Row(
                mainAxisSize: MainAxisSize.max,
                mainAxisAlignment: MainAxisAlignment.start,
                children: [
                  Text(
                    "Edit amount or description",
                    style: TextStyle(
                      fontSize: Fonts.size200,
                      color: LxColors.fgSecondary,
                      fontVariations: [Fonts.weightNormal],
                      letterSpacing: -0.25,
                    ),
                  ),
                ],
              ),
              icon: const Icon(
                LxIcons.edit,
                size: Fonts.size300,
                color: LxColors.fgSecondary,
                opticalSize: LxIcons.opszDense,
                weight: LxIcons.weightNormal,
              ),
            ),
          ),
        ],
      );
    }

    // Small "Edit" button
    return TextButton.icon(
      onPressed: this.onEdit,
      label: const Text(
        "Edit",
        style: TextStyle(
          fontSize: Fonts.size200,
          color: LxColors.fgSecondary,
          letterSpacing: -0.25,
        ),
      ),
      icon: const Icon(
        LxIcons.edit,
        size: Fonts.size300,
        color: LxColors.fgSecondary,
      ),
    );
  }
}

/// Code display row with copy button for [PaymentQrCard].
class _PaymentQrCardCodeRow extends StatelessWidget {
  const _PaymentQrCardCodeRow({required this.code, required this.onCopy});

  final String? code;
  final VoidCallback onCopy;

  @override
  Widget build(BuildContext context) {
    final code = this.code;

    const double buttonWidth = Space.s950;
    const double buttonHeight = Space.s600;
    const double buttonPadHoriz = Space.s300;
    const double fontSize = Fonts.size100;
    const Color fontColor = LxColors.grey550;

    if (code != null) {
      // Align text with QR code
      return Transform.translate(
        offset: const Offset(-buttonPadHoriz, Space.s0),
        child: TextButton.icon(
          onPressed: this.onCopy,
          icon: Text(
            address_format.ellipsizeBtcAddress(code),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: fontSize, color: fontColor),
          ),
          label: const Icon(
            LxIcons.copy,
            opticalSize: LxIcons.opszDense,
            weight: LxIcons.weightNormal,
            size: Fonts.size300,
            color: fontColor,
          ),
          style: const ButtonStyle(
            padding: WidgetStatePropertyAll(
              EdgeInsets.symmetric(
                vertical: Space.s0,
                horizontal: buttonPadHoriz,
              ),
            ),
            minimumSize: WidgetStatePropertyAll(
              Size(buttonWidth, buttonHeight),
            ),
            maximumSize: WidgetStatePropertyAll(Size.fromHeight(buttonHeight)),
            visualDensity: VisualDensity(horizontal: 0.0, vertical: 0.0),
            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          ),
        ),
      );
    } else {
      return const SizedBox(
        width: buttonWidth,
        height: buttonHeight,
        child: Center(
          child: FilledTextPlaceholder(
            color: LxColors.background,
            style: TextStyle(fontSize: fontSize, color: fontColor),
          ),
        ),
      );
    }
  }
}
