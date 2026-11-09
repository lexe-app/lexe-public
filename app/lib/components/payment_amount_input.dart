/// The payment amount input.
library;

import 'package:app_rs_dart/ffi/api.dart' show FiatRate;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart';
import 'package:lexeapp/components.dart' show baseInputDecoration;
import 'package:lexeapp/currency_format.dart' as currency_format;
import 'package:lexeapp/input_formatter.dart' show DecimalInputFormatter;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/style.dart' show Fonts, LxColors, Space;

/// A sat is 1000 msat, so an msat amount is sats with 3 decimal places.
const int _msatDecimalPlaces = 3;

/// A large, auto-formatting payment amount input.
///
/// The amount is BTC-denominated, but given a [fiatRate] it is also shown in
/// fiat.
///
/// Read the entered amount (in msat) via a [GlobalKey]: pass a
/// `GlobalKey<PaymentAmountInputState>` as [key], then read the live
/// [PaymentAmountInputState.msat] or call [PaymentAmountInputState.validate].
class PaymentAmountInput extends StatefulWidget {
  const PaymentAmountInput({
    super.key,
    required this.allowEmpty,
    required this.allowZero,
    this.fiatRate,
    this.validate,
    this.onMsatAmountChanged,
    this.onEditingComplete,
    this.focusNode,
    this.initialMsatValue,
    this.decimal = false,
  });

  /// If true, `.validate()` will allow an empty field value (`null`).
  final bool allowEmpty;

  /// If true, `.validate()` will allow a zero field value (`0`).
  final bool allowZero;

  /// The fiat rate the amount is converted with, or `null` for BTC only.
  final FiatRate? fiatRate;

  /// Additional validation to perform on the value. We already validate that
  /// the value is a non-zero unsigned integer. Return `Err(null)` to prevent
  /// submission without displaying an error bar.
  final Result<(), String> Function({required int msat})? validate;

  /// Called with the parsed amount in msat whenever the input changes; `null`
  /// when the field is empty or invalid.
  final ValueChanged<int?>? onMsatAmountChanged;

  final VoidCallback? onEditingComplete;

  final FocusNode? focusNode;

  /// Initial amount to prefill the field with, in msat.
  final int? initialMsatValue;

  /// When true, accept sub-sat (msat) precision via a decimal keyboard (up to
  /// 3 decimal places). When false, only whole sats can be entered, and the
  /// exposed [PaymentAmountInputState.msat] is always a multiple of 1000.
  final bool decimal;

  @override
  State<PaymentAmountInput> createState() => PaymentAmountInputState();
}

class PaymentAmountInputState extends State<PaymentAmountInput> {
  final GlobalKey<FormFieldState<String>> _fieldKey = GlobalKey();

  // Use whole sats, unless [PaymentAmountInput.decimal] is true.
  late final DecimalInputFormatter _formatter = DecimalInputFormatter(
    maxDecimalPlaces: this.widget.decimal ? _msatDecimalPlaces : 0,
  );

  /// The [PaymentAmountInput.initialMsatValue] rendered by the field.
  // Truncates in non-decimal mode.
  late final String _initialText = this._formatter.formatInt(
    // Prefill with 0 for style; doesn't affect input UX.
    this.widget.initialMsatValue ?? 0,
    numDecimalPlaces: _msatDecimalPlaces,
  );

  /// The entered amount in msat, or `null` when the field is empty or invalid.
  late final ValueNotifier<int?> _msat = ValueNotifier(
    // Seed by reading [_initialText] back, to ensure agreement
    this._formatter
        .tryParse(this._initialText, numDecimalPlaces: _msatDecimalPlaces)
        .ok,
  );
  ValueListenable<int?> get msat => this._msat;

  /// The rate for the conversion shown alongside BTC, or `null` without one.
  late final FiatRate? _fiatRate = this.widget.fiatRate;

  final ValueNotifier<String?> _errorText = ValueNotifier(null);

  /// Run validation, surfacing an error message on failure; returns whether the
  /// entered amount is valid.
  bool validate() => this._fieldKey.currentState?.validate() ?? false;

  // Parse the input field [text] into msat, store it in [_msat], and notify
  // [PaymentAmountInput.onMsatAmountChanged] (this is the text field's
  // `onChanged` hook).
  void _inputValueToMsat(String text) {
    final msat = this._formatter
        .tryParse(text, numDecimalPlaces: _msatDecimalPlaces)
        .ok;
    this._msat.value = msat;
    this.widget.onMsatAmountChanged?.call(msat);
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

    final int msat;
    switch (this._formatter.tryParse(
      maybeAmountStr,
      numDecimalPlaces: _msatDecimalPlaces,
    )) {
      case Ok(:final ok):
        msat = ok;
      case Err():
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
  void dispose() {
    this._errorText.dispose();
    this._msat.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // Check locale-specific positioning by formatting a dummy amount
    // Call formatSatsAmount on a dummy value using currently active locale
    final formattedTest = currency_format.formatSatsAmount(
      69,
      bitcoinSymbol: true,
    );

    final currencyOnRight = formattedTest.endsWith("₿");

    // Common text style for amount input and bitcoin symbol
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

    // Clean up
    textPainter.dispose();

    // "₿ <amount>" or "<amount> ₿" depending on locale
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          mainAxisSize: MainAxisSize.min,
          children: [
            // Left bitcoin symbol (only if locale uses prefix)
            if (!currencyOnRight)
              Text(
                "₿ ",
                style: amountTextStyle.copyWith(color: LxColors.grey700),
              ),
            Flexible(
              // The text field with intrinsic width
              child: IntrinsicWidth(
                child: TextFormField(
                  key: this._fieldKey,
                  autofocus: true,
                  keyboardType: TextInputType.numberWithOptions(
                    signed: false,
                    decimal: this.widget.decimal,
                  ),
                  initialValue: this._initialText,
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
                  inputFormatters: [this._formatter],
                  style: amountTextStyle,
                ),
              ),
            ),
            // Right bitcoin symbol (only if locale uses suffix)
            if (currencyOnRight)
              Text(
                " ₿",
                style: amountTextStyle.copyWith(color: LxColors.grey700),
              ),
          ],
        ),
        if (this._fiatRate != null)
          ValueListenableBuilder<int?>(
            valueListenable: this._msat,
            builder: (_, msat, _) => _ConversionAmountLine(
              amount: currency_format.formatFiat(
                currency_format.msatToBtc(msat ?? 0) * this._fiatRate.rate,
                this._fiatRate.fiat,
              ),
            ),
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

/// The amount in the other currency, e.g. "$1.34", below the field.
class _ConversionAmountLine extends StatelessWidget {
  const _ConversionAmountLine({required this.amount});

  final String amount;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: Space.s600,
    // Top-aligned, so the text sits right under the field; the box's unused
    // height below is the gap to the error line.
    child: Align(
      alignment: Alignment.topCenter,
      child: Text(
        this.amount,
        style: Fonts.fontUI.copyWith(
          fontSize: Fonts.size300,
          color: LxColors.grey600,
          height: 1.2,
        ),
      ),
    ),
  );
}
