/// The payment amount input.
library;

import 'package:app_rs_dart/ffi/api.dart'
    show FiatCurrency, FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt;
import 'package:app_rs_dart/ffi/types.dart' show BitcoinOrFiat;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart';
import 'package:lexeapp/components.dart'
    show FiatCurrencyPicker, SheetDragHandle, baseInputDecoration, satsCode;
import 'package:lexeapp/currency_format.dart' as currency_format;
import 'package:lexeapp/input_formatter.dart' show DecimalInputFormatter;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/style.dart' show Fonts, LxColors, LxIcons, Space;

/// A large, auto-formatting payment amount input.
///
/// The amount is in BTC. Given [fiatRates] and an [initialFiatCurrency], it is
/// also shown in that fiat, and the user can switch the field to type in fiat
/// instead, or tap the currency symbol for a menu of every input currency,
/// sats or any fiat.
///
/// Read the entered amount (in msat) via a [GlobalKey]: pass a
/// `GlobalKey<PaymentAmountInputState>` as [key], then read the live
/// [PaymentAmountInputState.msat] or call [PaymentAmountInputState.validate].
class PaymentAmountInput extends StatefulWidget {
  const PaymentAmountInput({
    super.key,
    required this.allowEmpty,
    required this.allowZero,
    this.fiatRates,
    this.initialFiatCurrency,
    this.lockCurrency = false,
    this.validate,
    this.onMsatAmountChanged,
    this.onValueChanged,
    this.onEditingComplete,
    this.focusNode,
    this.initialMsatValue,
    this.initialFiatValue,
    this.decimal = false,
  }) : assert(initialMsatValue == null || initialFiatValue == null),
       assert(initialFiatValue == null || initialFiatCurrency != null);

  /// If true, `.validate()` will allow an empty field value (`null`).
  final bool allowEmpty;

  /// If true, `.validate()` will allow a zero field value (`0`).
  final bool allowZero;

  /// Rates for every fiat currency the field can use, or `null` for BTC only.
  final FiatRates? fiatRates;

  /// The fiat currency offered alongside BTC at first, e.g. "USD". The field
  /// is BTC only if this is `null` or has no rate in [fiatRates].
  final String? initialFiatCurrency;

  /// If true, the field stays in the currency it starts in.
  final bool lockCurrency;

  /// Additional validation to perform on the value. We already validate that
  /// the value is a non-zero unsigned integer. Return `Err(null)` to prevent
  /// submission without displaying an error bar.
  final Result<(), String> Function({required int msat})? validate;

  /// Called with the parsed amount in msat whenever the input changes; `null`
  /// when the field is empty or invalid. See also [onValueChanged].
  final ValueChanged<int?>? onMsatAmountChanged;

  /// Called with the amount in the input currency whenever the input or that
  /// currency changes; `null` when the field is empty or invalid. See also
  /// [onMsatAmountChanged].
  final ValueChanged<BitcoinOrFiat?>? onValueChanged;

  final VoidCallback? onEditingComplete;

  final FocusNode? focusNode;

  /// Initial amount to prefill the field with, in msat.
  final int? initialMsatValue;

  /// Initial amount to prefill the field with, as a decimal string in
  /// [initialFiatCurrency], e.g. "20.50". Starts the field in that currency,
  /// rounded half up to its minor units. Requires a rate in [fiatRates].
  final String? initialFiatValue;

  /// When true, accept sub-sat (msat) precision via a decimal keyboard (up to
  /// 3 decimal places). When false, only whole sats can be entered, and the
  /// exposed [PaymentAmountInputState.msat] is always a multiple of 1000.
  final bool decimal;

  @override
  State<PaymentAmountInput> createState() => PaymentAmountInputState();
}

class PaymentAmountInputState extends State<PaymentAmountInput>
    with SingleTickerProviderStateMixin {
  final GlobalKey<FormFieldState<String>> _fieldKey = GlobalKey();

  late final _Btc _btc = _Btc(decimal: this.widget.decimal);

  /// The fiat currency offered alongside BTC.
  late _Fiat? _fiat = switch (this.widget.initialFiatCurrency) {
    null => null,
    final code => switch (this.widget.fiatRates?.findByFiat(code)) {
      null => null,
      final rate => _Fiat(rate, decimal: this.widget.decimal),
    },
  };

  late _InputCurrency _inputCurrency = switch (this._fiat) {
    final fiat? when this.widget.initialFiatValue != null => fiat,
    _ => this._btc,
  };

  /// Whether the currency sheet is up.
  final ValueNotifier<bool> _pickingInputCurrency = ValueNotifier(false);

  /// The hero row's vertical offset in points, toward the converted amount.
  late final AnimationController _heroOffset = AnimationController.unbounded(
    vsync: this,
  );

  late final TextEditingController _controller = TextEditingController(
    text: switch ((this._inputCurrency, this.widget.initialFiatValue)) {
      (final _Fiat fiat, final fiatValue?) => fiat.formatDecimal(fiatValue),
      // Prefill with 0 for style; doesn't affect input UX.
      _ => this._btc.format(this.widget.initialMsatValue ?? 0),
    },
  );

  /// The entered amount in msat, or `null` when the field is empty or invalid.
  late final ValueNotifier<int?> _msat = ValueNotifier(
    // Seed by reading the initial text back, to ensure agreement
    this._inputCurrency.parseIntoMsat(this._controller.text),
  );
  ValueListenable<int?> get msat => this._msat;

  /// The entered amount in the input currency, or `null` when the field is
  /// empty or invalid.
  BitcoinOrFiat? get value =>
      this._inputCurrency.parseValue(this._controller.text);

  /// The rate of the fiat currency offered alongside BTC, which the user may
  /// have picked over [PaymentAmountInput.initialFiatCurrency].
  FiatRate? get fiatRate => this._fiat?.rate;

  final ValueNotifier<String?> _errorText = ValueNotifier(null);

  /// Run validation, surfacing an error message on failure; returns whether the
  /// entered amount is valid.
  bool validate() => this._fieldKey.currentState?.validate() ?? false;

  /// Swap the field between BTC and [_fiat]. The hero row and the converted
  /// amount move toward each other as they trade values, far enough to show
  /// which way the values went but never enough to meet.
  Future<void> _toggleInputCurrency() async {
    final fiat = this._fiat;
    if (fiat == null || this._heroOffset.isAnimating) return;
    final other = switch (this._inputCurrency) {
      _Btc() => fiat,
      _Fiat() => this._btc,
    };
    if (MediaQuery.disableAnimationsOf(this.context)) {
      return this._setInputCurrency(other);
    }

    // The hero row's stops, in points.
    const windUp = -3.0;
    const apex = 5.0;
    const overshoot = -2.5;
    final offset = this._heroOffset;
    await offset.animateTo(
      windUp,
      duration: const Duration(milliseconds: 90),
      curve: Curves.easeOutCubic,
    );
    await offset.animateTo(apex, duration: const Duration(milliseconds: 72));
    this._setInputCurrency(other);
    // Leaves the apex at the fling's speed and overshoots past rest before
    // settling.
    await offset.animateTo(
      overshoot,
      duration: const Duration(milliseconds: 116),
      curve: Curves.easeOut,
    );
    await offset.animateTo(
      0.0,
      duration: const Duration(milliseconds: 90),
      curve: Curves.easeInOut,
    );
  }

  /// Let the user pick the input currency: sats or a fiat currency.
  Future<void> _pickInputCurrency(FiatRates fiatRates) async {
    final selected = switch (this._inputCurrency) {
      _Btc() => satsCode,
      _Fiat(:final rate) => rate.fiat,
    };
    this._pickingInputCurrency.value = true;
    final code = await showModalBottomSheet<String>(
      context: this.context,
      backgroundColor: LxColors.background,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (_) =>
          _InputCurrencySheet(fiatRates: fiatRates, selected: selected),
    );
    if (!this.mounted) return;
    this._pickingInputCurrency.value = false;
    if (code == null) return;

    if (code == satsCode) return this._setInputCurrency(this._btc);
    final rate = fiatRates.findByFiat(code);
    if (rate == null) return;
    final fiat = _Fiat(rate, decimal: this.widget.decimal);
    this._fiat = fiat;
    this._setInputCurrency(fiat);
  }

  /// Switch the field to [inputCurrency]. Only the text changes, not the
  /// stored amount, so switching back and forth never rounds it.
  void _setInputCurrency(_InputCurrency inputCurrency) {
    final msat = this._msat.value;
    final text = (msat == null) ? "" : inputCurrency.format(msat);
    this.setState(() {
      this._inputCurrency = inputCurrency;
      this._controller.value = TextEditingValue(
        text: text,
        selection: TextSelection.collapsed(offset: text.length),
      );
    });
    this.widget.onValueChanged?.call(inputCurrency.parseValue(text));
  }

  // Parse the input field [text] into msat, store it in [_msat], and notify
  // [PaymentAmountInput.onMsatAmountChanged] and
  // [PaymentAmountInput.onValueChanged] (this is the text field's `onChanged`
  // hook).
  void _inputValueToMsat(String text) {
    final msat = this._inputCurrency.parseIntoMsat(text);
    this._msat.value = msat;
    this.widget.onMsatAmountChanged?.call(msat);
    this.widget.onValueChanged?.call(this._inputCurrency.parseValue(text));
  }

  // Capture the validation output and store the error message as state.
  String? _validator(String? input) {
    this._errorText.value = this._validateAmountStr(input).err;
    return this._errorText.value;
  }

  Result<(), String> _validateAmountStr(String? maybeAmountStr) {
    if (maybeAmountStr == null || maybeAmountStr.isEmpty) {
      if (this.widget.allowEmpty) {
        return const Ok(());
      } else {
        return const Err("");
      }
    }

    // In fiat mode the text is a rounded rendering of the amount, so check the
    // amount itself, not the text.
    final msat = this._msat.value;
    if (msat == null) {
      return const Err("Amount must be a number.");
    }

    if (!this.widget.allowZero && msat == 0) {
      return const Err("");
    }

    if (msat < 0) {
      return const Err("");
    }

    final validate = this.widget.validate;
    return (validate != null) ? validate(msat: msat) : const Ok(());
  }

  @override
  void initState() {
    super.initState();
    assert(
      this.widget.initialFiatValue == null || this._fiat != null,
      "initialFiatValue needs a rate for initialFiatCurrency in fiatRates",
    );
  }

  @override
  void dispose() {
    this._controller.dispose();
    this._errorText.dispose();
    this._msat.dispose();
    this._pickingInputCurrency.dispose();
    this._heroOffset.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final inputCurrency = this._inputCurrency;
    final fiat = this._fiat;
    final fiatRates = this.widget.fiatRates;

    // Check locale-specific positioning by formatting a dummy amount in the
    // currently active locale.
    final formattedTest = inputCurrency.displayFromMsat(69000);

    final currencyOnRight = formattedTest.endsWith(inputCurrency.symbol);

    // Common text style for amount input and currency symbol
    final amountTextStyle = Fonts.fontUI.copyWith(
      fontSize: Fonts.size800,
      fontVariations: [Fonts.weightMedium],
      letterSpacing: -0.5,
    );

    // Get the box's minWidth
    final textPainter = (TextPainter(
      text: TextSpan(text: '0', style: amountTextStyle),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
    )..layout());
    final minWidth = textPainter.width;
    textPainter.dispose();

    // Measure the symbol in the field's style.
    final symbolPainter = TextPainter(
      text: TextSpan(text: inputCurrency.symbol, style: amountTextStyle),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
    )..layout();
    // Half the symbol's width, with its padding and the gap to the digits.
    // Placed opposite the light symbol, it centers the row halfway between
    // the whole row and the dark digits alone.
    final counterweight = (symbolPainter.width + 3 * Space.s100) / 2;
    symbolPainter.dispose();

    final lockCurrency = this.widget.lockCurrency;
    final onPickInputCurrency =
        (lockCurrency || fiat == null || fiatRates == null)
        ? null
        : () => this._pickInputCurrency(fiatRates);

    // The converted amount mirrors the hero row, scaled to its smaller text.
    const conversionAmountScale =
        -_ConversionAmountLine.fontSize / Fonts.size800;
    final conversionAmountOffset = this._heroOffset.drive(
      Animatable.fromCallback((dy) => conversionAmountScale * dy),
    );

    // "₿ <amount>" or "<amount> ₿" depending on locale. Animated as one piece
    // during a fiat/BTC input swap.
    final heroRow = Row(
      mainAxisAlignment: MainAxisAlignment.center,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (currencyOnRight) SizedBox(width: counterweight),
        // Left currency symbol (only if locale uses prefix)
        if (!currencyOnRight)
          Padding(
            padding: const EdgeInsets.only(right: Space.s100),
            child: _InputCurrencySymbol(
              symbol: inputCurrency.symbol,
              style: amountTextStyle,
              onTap: onPickInputCurrency,
              held: this._pickingInputCurrency,
            ),
          ),
        Flexible(
          // The text field with intrinsic width
          child: IntrinsicWidth(
            child: TextFormField(
              key: this._fieldKey,
              autofocus: true,
              // iOS reads the keypad type only when the field takes focus, so
              // one keypad must serve both currencies. The decimal pad does,
              // as whole-sat BTC input rejects its separator anyway.
              keyboardType: TextInputType.numberWithOptions(
                signed: false,
                decimal: fiat != null || inputCurrency.decimal,
              ),
              controller: this._controller,
              focusNode: this.widget.focusNode,
              textDirection: TextDirection.ltr,
              textInputAction: TextInputAction.next,
              textAlign: TextAlign.left,
              // maxLength limits number to XXX,XXX,XXX,XXX to prevent overflow
              maxLength: 15,
              buildCounter:
                  (
                    context, {
                    required currentLength,
                    required isFocused,
                    maxLength,
                  }) => null,
              onChanged: this._inputValueToMsat,
              onEditingComplete: this.widget.onEditingComplete,
              validator: this._validator,
              // Error messages that are too long will be cut off because of IntrinsicWidth.
              // We hide the TextFormField error message and display it below in Column instead.
              errorBuilder: (_, _) => SizedBox.shrink(),
              decoration: baseInputDecoration.copyWith(
                hintText: "0",
                // Remove default padding to make it more compact
                contentPadding: EdgeInsets.zero,
                // Ensure there's no collapse of the field when empty
                constraints: BoxConstraints(minWidth: minWidth),
              ),
              inputFormatters: [inputCurrency.formatter],
              style: amountTextStyle,
            ),
          ),
        ),
        // Right currency symbol (only if locale uses suffix)
        if (currencyOnRight)
          Padding(
            padding: const EdgeInsets.only(left: Space.s100),
            child: _InputCurrencySymbol(
              symbol: inputCurrency.symbol,
              style: amountTextStyle,
              onTap: onPickInputCurrency,
              held: this._pickingInputCurrency,
            ),
          ),
        if (!currencyOnRight) SizedBox(width: counterweight),
      ],
    );

    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      mainAxisSize: MainAxisSize.min,
      children: [
        AnimatedBuilder(
          animation: this._heroOffset,
          builder: (_, child) => Transform.translate(
            offset: Offset(0, this._heroOffset.value),
            child: child,
          ),
          child: heroRow,
        ),
        if (fiat != null)
          ValueListenableBuilder<int?>(
            valueListenable: this._msat,
            builder: (_, msat, _) {
              final other = switch (inputCurrency) {
                _Btc() => fiat,
                _Fiat() => this._btc,
              };
              return _ConversionAmountLine(
                amount: other.displayFromMsat(msat ?? 0),
                amountOffset: conversionAmountOffset,
                // Mirror the hero row, whose light symbol may trail.
                glyphTrails: currencyOnRight,
                onToggle: lockCurrency ? null : this._toggleInputCurrency,
              );
            },
          ),
        // Error messages that are too long will be cut off because of IntrinsicWidth.
        // We hide the TextFormField error message above and display it here instead.
        Padding(
          padding: const EdgeInsets.only(top: 6.0),
          child: ValueListenableBuilder<String?>(
            valueListenable: this._errorText,
            builder: (_, value, _) => Text(
              value ?? "",
              style: Fonts.fontUI.copyWith(
                color: LxColors.errorText,
                fontSize: Fonts.size100,
              ),
              textAlign: TextAlign.center,
            ),
          ),
        ),
      ],
    );
  }
}

/// A currency the amount field can be denominated in.
sealed class _InputCurrency {
  /// Restricts and groups the field's text.
  DecimalInputFormatter get formatter;

  /// Shown beside the field, e.g. "₿" or "$".
  String get symbol;

  /// Whether the field takes a decimal separator.
  bool get decimal => this.formatter.maxDecimalPlaces > 0;

  /// The field text for [msat].
  String format(int msat);

  /// The msat amount the field [text] denotes, or `null` if it isn't one.
  int? parseIntoMsat(String text);

  /// The amount the field [text] denotes in this currency, or `null` if
  /// [text] isn't a valid amount.
  BitcoinOrFiat? parseValue(String text);

  /// [msat] as a display amount, e.g. "₿2,000" or "$1.34".
  String displayFromMsat(int msat);
}

class _Btc extends _InputCurrency {
  /// A sat is 1000 msat, so an msat amount is sats with 3 decimal places.
  static const int _msatDecimalPlaces = 3;

  _Btc({required bool decimal})
    : formatter = DecimalInputFormatter(
        maxDecimalPlaces: decimal ? _msatDecimalPlaces : 0,
      );

  @override
  final DecimalInputFormatter formatter;

  @override
  String get symbol => "₿";

  // Truncates to whole sats unless decimal.
  @override
  String format(int msat) =>
      this.formatter.formatInt(msat, numDecimalPlaces: _msatDecimalPlaces);

  @override
  int? parseIntoMsat(String text) =>
      this.formatter.tryParse(text, numDecimalPlaces: _msatDecimalPlaces).ok;

  @override
  BitcoinOrFiat? parseValue(String text) => switch (this.parseIntoMsat(text)) {
    null => null,
    final msat => BitcoinOrFiat.bitcoin(amountMsats: msat),
  };

  @override
  String displayFromMsat(int msat) => currency_format.formatMsatAmount(msat);
}

class _Fiat extends _InputCurrency {
  _Fiat(this.rate, {required bool decimal})
    : formatter = DecimalInputFormatter(
        maxDecimalPlaces: currency_format.fiatDecimalDigits(rate.fiat),
      ),
      msatPrecision = decimal ? 1 : 1000;

  final FiatRate rate;

  /// Typed amounts convert to a multiple of this many msat: whole sats, unless
  /// [PaymentAmountInput.decimal].
  final int msatPrecision;

  @override
  final DecimalInputFormatter formatter;

  @override
  String get symbol => currency_format.fiatSymbol(this.rate.fiat);

  @override
  String format(int msat) => this.formatter.formatInt(this._toMinor(msat));

  @override
  int? parseIntoMsat(String text) {
    final minor = this.formatter.tryParse(text).ok;
    return (minor == null) ? null : this._fromMinor(minor);
  }

  @override
  BitcoinOrFiat? parseValue(String text) {
    final minor = this.formatter.tryParse(text).ok;
    if (minor == null) return null;

    final places = this.formatter.maxDecimalPlaces;
    final amount = currency_format.minorToDecimal(minor, places);
    return BitcoinOrFiat.fiat(amount: amount, currency: this.rate.fiat);
  }

  @override
  String displayFromMsat(int msat) =>
      currency_format.formatFiat(this._toFiat(msat), this.rate.fiat);

  /// The field text for a decimal [amount], e.g. "20.129", rounded half up to
  /// minor units, or empty if too large.
  String formatDecimal(String amount) {
    final places = this.formatter.maxDecimalPlaces;
    return switch (currency_format.decimalToMinor(amount, places)) {
      null => "",
      final minor => this.formatter.formatInt(minor),
    };
  }

  double _toFiat(int msat) => currency_format.msatToBtc(msat) * this.rate.rate;

  /// [msat] in the currency's minor units (e.g. cents), rounded.
  int _toMinor(int msat) =>
      (this._toFiat(msat) * this.formatter.scaleFactor).round();

  /// [minor] units in msat, rounded to [msatPrecision], or `null` for a zero
  /// rate.
  int? _fromMinor(int minor) {
    final btc = minor / this.formatter.scaleFactor / this.rate.rate;
    final msat = btc * currency_format.satsPerBtc * 1000 / this.msatPrecision;
    return msat.isFinite ? msat.round() * this.msatPrecision : null;
  }
}

/// The field's currency symbol. Given [onTap], tapping it opens the currency
/// menu, with no visible affordance.
class _InputCurrencySymbol extends StatelessWidget {
  const _InputCurrencySymbol({
    required this.symbol,
    required this.style,
    required this.onTap,
    required this.held,
  });

  final String symbol;
  final TextStyle style;
  final VoidCallback? onTap;

  /// Whether to look pressed, as while the sheet it opened is up.
  final ValueListenable<bool> held;

  @override
  Widget build(BuildContext context) {
    final text = Text(
      this.symbol,
      style: this.style.copyWith(color: LxColors.grey700),
    );
    final onTap = this.onTap;
    if (onTap == null) {
      return Padding(
        padding: const EdgeInsets.symmetric(horizontal: Space.s100),
        child: text,
      );
    }

    // Opaque, so the tap's fading highlight beneath can't show through.
    final heldColor = Color.alphaBlend(
      Theme.of(context).highlightColor,
      LxColors.background,
    );
    return InkWell(
      onTap: onTap,
      customBorder: const StadiumBorder(),
      child: ValueListenableBuilder<bool>(
        valueListenable: this.held,
        builder: (_, held, child) => AnimatedContainer(
          // Snaps on at full highlight; fades out as the sheet lowers.
          duration: held ? Duration.zero : const Duration(milliseconds: 200),
          decoration: ShapeDecoration(
            shape: const StadiumBorder(),
            color: held ? heldColor : heldColor.withAlpha(0),
          ),
          padding: const EdgeInsets.all(Space.s100),
          child: child,
        ),
        child: text,
      ),
    );
  }
}

/// The amount in the other currency, e.g. "$1.34", below the field. Given
/// [onToggle], the whole width is one tap target, which switches the field to
/// that currency.
class _ConversionAmountLine extends StatelessWidget {
  const _ConversionAmountLine({
    required this.amount,
    required this.amountOffset,
    required this.glyphTrails,
    required this.onToggle,
  });

  final String amount;

  /// The amount's vertical offset through a currency swap.
  final Animation<double> amountOffset;

  /// Whether the swap glyph follows the amount rather than preceding it.
  final bool glyphTrails;

  final VoidCallback? onToggle;

  /// The amount's font size.
  static const double fontSize = Fonts.size300;

  @override
  Widget build(BuildContext context) {
    const iconSize = Fonts.size400;
    const iconGap = Space.s200;
    const lineHeight = 1.2;
    final style = Fonts.fontUI.copyWith(fontSize: fontSize, height: lineHeight);

    const glyph = RotatedBox(
      quarterTurns: 1,
      child: Icon(
        LxIcons.swapCurrency,
        size: iconSize,
        color: LxColors.grey700,
      ),
    );
    const glyphGap = SizedBox(width: iconGap);
    // Without [onToggle], a space as wide as the glyph takes the glyph's
    // place, which puts this amount's digits under the field's digits.
    final List<Widget> glyphSide = (this.onToggle != null)
        ? const [glyph, glyphGap]
        : const [SizedBox(width: iconSize)];
    final text = AnimatedBuilder(
      animation: this.amountOffset,
      builder: (_, child) => Transform.translate(
        offset: Offset(0, this.amountOffset.value),
        child: child,
      ),
      child: Text(this.amount, style: style.copyWith(color: LxColors.grey600)),
    );
    // Half the light glyph and its gap, opposite the glyph, centering the row
    // halfway between the whole row and the amount alone.
    const counterweight = SizedBox(width: (iconSize + iconGap) / 2);

    // Shorter than the field above, so a stray tap favors the field.
    const height = Space.s500;
    // Centers the ink on the text, which sits at the top of the tap box.
    const lift = (height - fontSize * lineHeight) / 2;

    return SizedBox(
      width: double.infinity,
      height: height,
      child: _LiftedInkWell(
        lift: lift,
        onTap: this.onToggle,
        // Top-aligned, so the text sits right under the field and the band's
        // unused height extends the tap target below it.
        child: Align(
          alignment: Alignment.topCenter,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: this.glyphTrails
                ? [counterweight, text, ...glyphSide.reversed]
                : [...glyphSide, text, counterweight],
          ),
        ),
      ),
    );
  }
}

/// An ink well that draws its ink [lift] above its tap box, for content that
/// sits at the top of the box.
class _LiftedInkWell extends InkResponse {
  const _LiftedInkWell({
    required this.lift,
    required super.onTap,
    required super.child,
  }) : super(containedInkWell: true, highlightShape: BoxShape.rectangle);

  final double lift;

  @override
  RectCallback? getRectCallback(RenderBox referenceBox) =>
      () => Offset(0, -this.lift) & referenceBox.size;
}

/// A bottom sheet to pick the input currency: sats, then every fiat currency.
/// Pops with the picked code, [satsCode] for sats.
class _InputCurrencySheet extends StatelessWidget {
  const _InputCurrencySheet({required this.fiatRates, required this.selected});

  final FiatRates fiatRates;
  final String selected;

  @override
  Widget build(BuildContext context) => SizedBox(
    // The picker's search field raises the keyboard on open. A fixed height
    // keeps the sheet in place whether or not the keyboard is up.
    height: MediaQuery.sizeOf(context).height * 0.85,
    child: Padding(
      padding: EdgeInsets.only(
        left: Space.s400,
        right: Space.s400,
        // Stay above the keyboard, or the home indicator while it's down.
        bottom:
            MediaQuery.viewInsetsOf(context).bottom +
            MediaQuery.paddingOf(context).bottom,
      ),
      child: Column(
        children: [
          const SheetDragHandle(),
          const SizedBox(height: Space.s300),
          // Shrinks above the keyboard rather than overflowing the sheet.
          Flexible(
            child: FiatCurrencyPicker(
              currencies: [
                const FiatCurrency(code: satsCode, name: "Bitcoin (sats)"),
                ...this.fiatRates.currencies(),
              ],
              selected: this.selected,
              onSelected: (code) => Navigator.of(context).pop(code),
              compact: true,
            ),
          ),
        ],
      ),
    ),
  );
}
