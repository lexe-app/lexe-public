/// Buy page: prompts the user for an amount, then calls the SDK's
/// `buy_with_cash_app` and opens the returned Cash App URL to fund the buy.
library;

import 'dart:async' show unawaited;

import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/app.dart' show AppHandle;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:lexeapp/components.dart'
    show
        LxBackButton,
        LxFilledButton,
        ScrollableSinglePageBody,
        showModalAsyncFlow;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput, PaymentAmountInputState;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/style.dart' show LxIcons, Space;
import 'package:lexeapp/url.dart' as url;

class BuyPage extends StatefulWidget {
  const BuyPage({
    super.key,
    required this.app,
    required this.fiatRate,
    required this.fiatRates,
  });

  final AppHandle app;

  /// Fiat rate for displaying fiat equivalent.
  final ValueListenable<FiatRate?> fiatRate;

  /// All fiat rates, for switching the amount input's currency.
  final ValueListenable<FiatRates?> fiatRates;

  @override
  State<BuyPage> createState() => _BuyPageState();
}

class _BuyPageState extends State<BuyPage> {
  /// The Rust SDK enforces MINIMUM_BUY_SATS = 5000;
  /// mirror it here for inline validation.
  static const int minimumBuySats = 5000;

  final GlobalKey<PaymentAmountInputState> amountKey = GlobalKey();

  /// The fiat rate when this page was shown.
  late final FiatRate? frozenFiatRate = this.widget.fiatRate.value;

  /// All fiat rates when this page was shown.
  late final FiatRates? frozenFiatRates = this.widget.fiatRates.value;

  Result<(), String> validateMsatAmount({required int msat}) =>
      (msat ~/ 1000) >= minimumBuySats
      ? const Ok(())
      : const Err("Enter at least ₿5000");

  Future<void> onConfirm() async {
    final amountInput = this.amountKey.currentState!;
    if (!amountInput.validate()) return;

    // `allowEmpty/Zero: false` + [validateMsatAmount] guarantee `amountSats >= minSats`.
    final amountSats = amountInput.msat.value! ~/ 1000;

    info("BuyPage: Buying $amountSats sats with Cash App");

    final result = await showModalAsyncFlow(
      context: this.context,
      future: Result.tryFfiAsync(
        () => this.widget.app.buyWithCashApp(amountSats: amountSats),
      ),
      errorBuilder: (context, err) => AlertDialog(
        title: const Text("Failed to start Cash App buy"),
        content: Text(err.message),
        scrollable: true,
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text("Close"),
          ),
        ],
      ),
    );

    if (!this.mounted || result == null) return;
    if (result case Ok(:final ok)) {
      info("BuyPage: opening Cash App");
      unawaited(url.open(ok));
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
      ),
      body: ScrollableSinglePageBody(
        body: [
          const SizedBox(height: Space.s300),
          MarkdownBody(
            data: '''
# Enter an amount to buy

*You'll be redirected to Cash App to complete your Bitcoin purchase.*
*Available in the US only.*

Cash App buys are instant!
Your Bitcoin will land directly into Lexe Wallet. ⚡️

Make sure to set up Cash App on this device before you proceed.
''',
          ),
          const SizedBox(height: Space.s700),

          PaymentAmountInput(
            key: this.amountKey,
            initialFiatCurrency: this.frozenFiatRate?.fiat,
            fiatRates: this.frozenFiatRates,
            allowEmpty: false,
            allowZero: false,
            validate: this.validateMsatAmount,
            onEditingComplete: this.onConfirm,
          ),
        ],
        bottom: LxFilledButton.tonal(
          label: const Text("To Cash App"),
          icon: const Icon(LxIcons.next),
          onTap: this.onConfirm,
        ),
      ),
    );
  }
}
