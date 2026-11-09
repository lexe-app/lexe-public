import 'package:app_rs_dart/ffi/api.dart' show UserSettings;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt;
import 'package:flutter/material.dart';
import 'package:lexeapp/components.dart'
    show
        ErrorMessage,
        FiatCurrencyPicker,
        HeadingText,
        LxBackButton,
        ScrollableSinglePageBody,
        SubheadingText;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/service/fiat_rates.dart' show FiatRateService;
import 'package:lexeapp/service/user_settings.dart' show UserSettingsService;
import 'package:lexeapp/style.dart' show Space;

/// This page lets users edit their settings, e.g. their preferred fiat
/// currency.
// TODO(nicole): Move the fiat currency picker to its own page once there are
// more settings.
class SettingsPage extends StatelessWidget {
  const SettingsPage({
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
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      HeadingText(text: "Settings"),
                      SizedBox(height: Space.s400),
                      SubheadingText(text: "Fiat currency"),
                    ],
                  ),
                ),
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
    // Ignore picks while an update is in flight
    if (this.widget.userSettingsService.isUpdating.value) return;
    // Ignore re-picks of the current currency.
    final current = this.widget.userSettingsService.preferredFiatCurrency.value;
    if (fiatCurrency == current) return;

    final res = await this.widget.userSettingsService.update(
      preferredFiatCurrency: fiatCurrency,
    );
    if (!this.mounted) return;

    this.errorMessage.value = switch (res) {
      Ok() => null,
      Err(:final err) => ErrorMessage(
        title: "Failed to update fiat currency",
        message: err,
      ),
    };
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
