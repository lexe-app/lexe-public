import 'dart:async' show unawaited;

import 'package:app_rs_dart/ffi/api.dart' show FiatCurrency, UserSettings;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt, fiatCurrencies;
import 'package:flutter/material.dart';
import 'package:lexeapp/components.dart'
    show
        ErrorMessage,
        FiatCurrencyLabel,
        FiatCurrencyPicker,
        HeadingText,
        InfoCard,
        LxBackButton,
        ScrollableSinglePageBody;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/service/fiat_rates.dart' show FiatRateService;
import 'package:lexeapp/service/user_settings.dart' show UserSettingsService;
import 'package:lexeapp/style.dart' show Fonts, LxColors, LxIcons, Space;

/// Lists the user's settings, each card opening a page to change it.
class SettingsPage extends StatelessWidget {
  const SettingsPage({
    super.key,
    required this.fiatRateService,
    required this.userSettingsService,
  });

  final FiatRateService fiatRateService;
  final UserSettingsService userSettingsService;

  void onFiatCurrencyTap(BuildContext context) {
    Navigator.of(context).push(
      MaterialPageRoute(
        builder: (context) => FiatCurrencyPage(
          fiatRateService: this.fiatRateService,
          userSettingsService: this.userSettingsService,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    const cardPad = Space.s300;

    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
      ),
      body: ScrollableSinglePageBody(
        padding: const EdgeInsets.symmetric(horizontal: Space.s600 - cardPad),
        body: [
          const Padding(
            padding: EdgeInsets.symmetric(horizontal: cardPad),
            child: HeadingText(text: "Settings"),
          ),
          const SizedBox(height: Space.s200),
          ValueListenableBuilder(
            valueListenable: this.userSettingsService.preferredFiatCurrency,
            builder: (context, fiatCurrency, _) {
              final code = fiatCurrency ?? UserSettings.defaultFiatCurrency();
              final currency =
                  fiatCurrencies[code] ?? FiatCurrency(code: code, name: "");
              return _SettingCard(
                header: "Fiat currency",
                onTap: () => this.onFiatCurrencyTap(context),
                child: FiatCurrencyLabel(currency: currency),
              );
            },
          ),
        ],
      ),
    );
  }
}

/// A setting's card: its header over a rule, then its current value and an
/// edit icon.
class _SettingCard extends StatelessWidget {
  const _SettingCard({
    required this.header,
    required this.onTap,
    required this.child,
  });

  final String header;
  final VoidCallback onTap;

  /// The setting's current value.
  final Widget child;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Padding(
        padding: const EdgeInsets.only(left: Space.s300, top: Space.s200),
        child: Text(
          this.header,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size300,
            fontVariations: [Fonts.weightMedium],
            color: LxColors.fgSecondary,
          ),
        ),
      ),
      const SizedBox(height: Space.s300 / 2),
      const ColoredBox(color: LxColors.grey825, child: SizedBox(height: 1)),
      InfoCard(
        children: [
          InkWell(
            onTap: this.onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: Space.s300,
                vertical: Space.s300 / 2,
              ),
              child: Row(
                children: [
                  Expanded(child: this.child),
                  const SizedBox(width: Space.s400),
                  const Icon(
                    LxIcons.edit,
                    size: Fonts.size300,
                    color: LxColors.grey650,
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    ],
  );
}

/// Lets the user pick their preferred fiat currency.
class FiatCurrencyPage extends StatelessWidget {
  const FiatCurrencyPage({
    super.key,
    required this.fiatRateService,
    required this.userSettingsService,
  });

  final FiatRateService fiatRateService;
  final UserSettingsService userSettingsService;

  @override
  Widget build(BuildContext context) {
    const cardPad = Space.s300;

    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
      ),
      body: ScrollableSinglePageBody(
        padding: const EdgeInsets.symmetric(horizontal: Space.s600 - cardPad),
        bodySlivers: [
          // Exactly fill the screen, so the page never scrolls and the
          // currency list shrinks to fit above the keyboard.
          SliverFillRemaining(
            hasScrollBody: true,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Padding(
                  padding: EdgeInsets.symmetric(horizontal: cardPad),
                  child: HeadingText(text: "Fiat currency"),
                ),
                const SizedBox(height: Space.s200),
                Expanded(
                  child: _FiatCurrencySetting(
                    fiatRateService: this.fiatRateService,
                    userSettingsService: this.userSettingsService,
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// The fiat currency picker, bound to the preferred-currency setting.
class _FiatCurrencySetting extends StatefulWidget {
  const _FiatCurrencySetting({
    required this.fiatRateService,
    required this.userSettingsService,
  });

  final FiatRateService fiatRateService;
  final UserSettingsService userSettingsService;

  @override
  State<_FiatCurrencySetting> createState() => _FiatCurrencySettingState();
}

class _FiatCurrencySettingState extends State<_FiatCurrencySetting> {
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  @override
  void dispose() {
    this.errorMessage.dispose();
    super.dispose();
  }

  Future<void> onFiatCurrencySelected(String fiatCurrency) async {
    final userSettingsService = this.widget.userSettingsService;
    // Ignore picks while an update is in flight
    if (userSettingsService.isUpdating.value) return;

    // Re-picking the current currency just closes the page.
    if (fiatCurrency == userSettingsService.preferredFiatCurrency.value) {
      unawaited(Navigator.of(this.context).maybePop());
      return;
    }

    final res = await userSettingsService.update(
      preferredFiatCurrency: fiatCurrency,
    );
    if (!this.mounted) return;

    switch (res) {
      case Ok():
        _popIfCurrent(this.context);
      case Err(:final err):
        this.errorMessage.value = ErrorMessage(
          title: "Failed to update fiat currency",
          message: err,
        );
    }
  }

  @override
  Widget build(BuildContext context) {
    final fiatRateService = this.widget.fiatRateService;
    final userSettingsService = this.widget.userSettingsService;

    return ListenableBuilder(
      listenable: Listenable.merge([
        fiatRateService.fiatRates,
        userSettingsService.preferredFiatCurrency,
        this.errorMessage,
      ]),
      builder: (context, child) => FiatCurrencyPicker(
        currencies: fiatRateService.fiatRates.value?.currencies(),
        selected:
            userSettingsService.preferredFiatCurrency.value ??
            UserSettings.defaultFiatCurrency(),
        onSelected: this.onFiatCurrencySelected,
        errorMessage: this.errorMessage.value,
      ),
    );
  }
}

/// Closes the page after a save, unless the user already tapped back. The page
/// stays mounted while it animates out, so a second pop would close the page
/// below it too.
void _popIfCurrent(BuildContext context) {
  final isCurrent = ModalRoute.of(context)?.isCurrent ?? false;
  if (isCurrent) unawaited(Navigator.of(context).maybePop());
}
