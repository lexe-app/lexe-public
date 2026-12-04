import 'dart:async' show unawaited;

import 'package:app_rs_dart/ffi/api.dart'
    show FiatCurrency, FiatRate, FiatRates, UserSettings;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt, fiatCurrencies;
import 'package:app_rs_dart/ffi/form.dart' as form;
import 'package:app_rs_dart/ffi/types.dart' show Network;
import 'package:flutter/material.dart';
import 'package:lexeapp/address_format.dart' as address_format;
import 'package:lexeapp/clipboard.dart' show LxClipboard;
import 'package:lexeapp/components.dart'
    show
        BalancedText,
        ErrorMessage,
        ErrorMessageSection,
        FiatCurrencyLabel,
        FiatCurrencyPicker,
        HeadingText,
        InfoCard,
        LxBackButton,
        LxFilledButton,
        ScrollableSinglePageBody,
        SubheadingText;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput, PaymentAmountInputState;
import 'package:lexeapp/currency_format.dart' as currency_format;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/scan.dart' show QrScanner;
import 'package:lexeapp/service/fiat_rates.dart' show FiatRateService;
import 'package:lexeapp/service/user_settings.dart' show UserSettingsService;
import 'package:lexeapp/style.dart' show Fonts, LxColors, LxIcons, Space;

/// Lists the user's settings, each card opening a page to change it.
class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.fiatRateService,
    required this.network,
    required this.userSettingsService,
  });

  final FiatRateService fiatRateService;
  final Network network;
  final UserSettingsService userSettingsService;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  @override
  void initState() {
    super.initState();
    final userSettingsService = this.widget.userSettingsService;
    if (userSettingsService.userSettings.value == null) {
      unawaited(userSettingsService.fetch());
    }
  }

  @override
  void dispose() {
    this.errorMessage.dispose();
    super.dispose();
  }

  void onFiatCurrencyTap() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => FiatCurrencyPage(
          fiatRateService: this.widget.fiatRateService,
          userSettingsService: this.widget.userSettingsService,
        ),
      ),
    );
  }

  void openAutoWithdrawPage(
    UserSettings settings, {
    required bool unpauseOnSave,
  }) {
    final fiatRateService = this.widget.fiatRateService;
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => AutoWithdrawPage(
          fiatRate: fiatRateService.fiatRate.value,
          fiatRates: fiatRateService.fiatRates.value,
          network: this.widget.network,
          unpauseOnSave: unpauseOnSave,
          settings: settings,
          userSettingsService: this.widget.userSettingsService,
        ),
      ),
    );
  }

  Future<void> onAutoWithdrawChanged(UserSettings settings, bool on) async {
    this.errorMessage.value = null;

    final hasValues =
        settings.autoWithdrawThresholdSats != null &&
        settings.autoWithdrawAddress != null;
    if (on && !hasValues) {
      this.openAutoWithdrawPage(settings, unpauseOnSave: true);
      return;
    }

    final res = await this.widget.userSettingsService.update(
      autoWithdrawPaused: !on,
    );
    if (!this.mounted) return;

    this.errorMessage.value = switch (res) {
      Ok() => null,
      Err(:final err) => ErrorMessage(
        title: "Failed to update auto-withdraw",
        message: err,
      ),
    };
  }

  @override
  Widget build(BuildContext context) {
    const cardPad = Space.s300;
    final userSettingsService = this.widget.userSettingsService;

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
            valueListenable: userSettingsService.preferredFiatCurrency,
            builder: (context, fiatCurrency, _) {
              final code = fiatCurrency ?? UserSettings.defaultFiatCurrency();
              final currency =
                  fiatCurrencies[code] ?? FiatCurrency(code: code, name: "");
              return _SettingCard(
                header: "Fiat currency",
                onTap: this.onFiatCurrencyTap,
                child: FiatCurrencyLabel(currency: currency),
              );
            },
          ),
          const SizedBox(height: Space.s400),
          ListenableBuilder(
            listenable: Listenable.merge([
              userSettingsService.userSettings,
              userSettingsService.isFetching,
              userSettingsService.isUpdating,
            ]),
            builder: (context, _) {
              final settings = userSettingsService.userSettings.value;
              final isUpdating = userSettingsService.isUpdating.value;
              final isOn =
                  settings != null &&
                  !settings.autoWithdrawPaused &&
                  settings.autoWithdrawThresholdSats != null &&
                  settings.autoWithdrawAddress != null;
              // Once the settings are known, dim the card while it's off.
              final dimmed = settings != null && !isOn;
              return _SettingCard(
                header: "Auto-withdraw",
                dimmed: dimmed,
                // Saving from the page overwrites the node's auto-withdraw
                // settings, so it opens only once they're known.
                onTap: (settings != null)
                    ? () => this.openAutoWithdrawPage(
                        settings,
                        unpauseOnSave: false,
                      )
                    : null,
                toggle: (
                  value: isOn,
                  onChanged: (settings != null && !isUpdating)
                      ? (on) => this.onAutoWithdrawChanged(settings, on)
                      : null,
                ),
                child: _AutoWithdrawLabel(
                  settings: settings,
                  isFetching: userSettingsService.isFetching.value,
                  dimmed: dimmed,
                ),
              );
            },
          ),
          ValueListenableBuilder(
            valueListenable: this.errorMessage,
            builder: (context, errorMessage, _) =>
                ErrorMessageSection(errorMessage),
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
    this.toggle,
    this.dimmed = false,
    required this.child,
  });

  final String header;

  /// Null leaves the card read-only.
  final VoidCallback? onTap;

  /// A switch at the header's right, which a tap anywhere on the header flips.
  final ({bool value, ValueChanged<bool>? onChanged})? toggle;

  /// Recedes the card, e.g. for a setting that is off.
  final bool dimmed;

  /// The setting's current value.
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final card = InfoCard(
      color: this.dimmed ? LxColors.grey950 : LxColors.grey1000,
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
                // Hidden but still sized, so the card keeps its height when it
                // becomes editable.
                Visibility.maintain(
                  visible: this.onTap != null,
                  child: Icon(
                    LxIcons.edit,
                    size: Fonts.size300,
                    color: this.dimmed ? LxColors.grey700 : LxColors.grey650,
                  ),
                ),
              ],
            ),
          ),
        ),
      ],
    );

    final toggle = this.toggle;
    final onToggle = toggle?.onChanged;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // Screen readers get the header and its switch as one control.
        MergeSemantics(
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: (toggle != null && onToggle != null)
                ? () => onToggle(!toggle.value)
                : null,
            child: Padding(
              padding: const EdgeInsets.only(
                left: Space.s300,
                top: Space.s200,
                bottom: Space.s300 / 2,
              ),
              // A switch's height, so every header is as tall as one with a
              // switch.
              child: SizedBox(
                height: 32.0,
                child: Row(
                  children: [
                    // Lowered toward the rule, off the switch's center.
                    Padding(
                      padding: const EdgeInsets.only(top: Space.s300),
                      child: Text(
                        this.header,
                        style: Fonts.fontUI.copyWith(
                          fontSize: Fonts.size300,
                          fontVariations: [Fonts.weightMedium],
                          color: LxColors.fgSecondary,
                          // Centers the capitals on the line.
                          leadingDistribution: TextLeadingDistribution.even,
                        ),
                      ),
                    ),
                    const Spacer(),
                    if (toggle != null)
                      Switch(
                        value: toggle.value,
                        onChanged: onToggle,
                        inactiveTrackColor: LxColors.grey1000,
                        activeTrackColor: LxColors.moneyGoUp,
                        inactiveThumbColor: LxColors.grey850,
                        materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                        padding: EdgeInsets.zero,
                      ),
                  ],
                ),
              ),
            ),
          ),
        ),
        const ColoredBox(color: LxColors.grey825, child: SizedBox(height: 1)),
        card,
      ],
    );
  }
}

/// The auto-withdraw setting on its card.
class _AutoWithdrawLabel extends StatelessWidget {
  const _AutoWithdrawLabel({
    required this.settings,
    required this.isFetching,
    required this.dimmed,
  });

  /// `null` until the node's settings load.
  final UserSettings? settings;
  final bool isFetching;
  final bool dimmed;

  @override
  Widget build(BuildContext context) {
    final valueStyle = Fonts.fontUI.copyWith(
      fontSize: Fonts.size300,
      fontVariations: [Fonts.weightMedium],
      color: this.dimmed ? LxColors.grey550 : LxColors.foreground,
    );

    final secondaryStyle = Fonts.fontUI.copyWith(
      fontSize: Fonts.size200,
      color: this.dimmed ? LxColors.grey600 : LxColors.fgSecondary,
    );
    Widget lines(String first, String second) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(first, style: valueStyle),
        const SizedBox(height: Space.s100),
        Text(second, style: secondaryStyle),
      ],
    );

    final settings = this.settings;
    if (settings == null) {
      return Stack(
        alignment: AlignmentDirectional.centerStart,
        children: [
          // Blank lines, so the card keeps a loaded card's height.
          Visibility.maintain(visible: false, child: lines(" ", " ")),
          if (this.isFetching)
            const SizedBox.square(
              dimension: Fonts.size200,
              child: CircularProgressIndicator(
                strokeWidth: 2.0,
                color: LxColors.grey750,
              ),
            )
          else
            Text(
              "Couldn't load",
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size300,
                color: LxColors.fgTertiary,
              ),
            ),
        ],
      );
    }

    final thresholdSats = settings.autoWithdrawThresholdSats;
    final address = settings.autoWithdrawAddress;
    return lines(
      (thresholdSats != null)
          ? "Above ${_formatSats(thresholdSats)}"
          : "No amount set",
      (address != null)
          ? "to ${address_format.ellipsizeBtcAddress(address)}"
          : "No address set",
    );
  }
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

/// Lets the user set auto-withdraw's threshold and address.
class AutoWithdrawPage extends StatefulWidget {
  const AutoWithdrawPage({
    super.key,
    required this.fiatRate,
    required this.fiatRates,
    required this.network,
    required this.unpauseOnSave,
    required this.settings,
    required this.userSettingsService,
  });

  final FiatRate? fiatRate;
  final FiatRates? fiatRates;
  final Network network;

  /// Whether saving also unpauses auto-withdraw.
  final bool unpauseOnSave;

  /// The node's settings, which the inputs start from.
  final UserSettings settings;

  final UserSettingsService userSettingsService;

  @override
  State<AutoWithdrawPage> createState() => _AutoWithdrawPageState();
}

class _AutoWithdrawPageState extends State<AutoWithdrawPage> {
  static final int minThresholdSats =
      UserSettings.minAutoWithdrawThresholdSats();

  final GlobalKey<PaymentAmountInputState> amountKey = GlobalKey();
  final FocusNode amountFocus = FocusNode();
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  late final int? initialThresholdMsat =
      switch (this.widget.settings.autoWithdrawThresholdSats) {
        final sats? => sats * 1000,
        null => null,
      };

  /// The amount in the field. `null` while it's empty or invalid.
  late final ValueNotifier<int?> thresholdMsat = ValueNotifier(
    this.initialThresholdMsat,
  );

  late final TextEditingController addressController = TextEditingController(
    text: this.widget.settings.autoWithdrawAddress,
  );

  @override
  void initState() {
    super.initState();
    // Any edit clears the last save's error.
    Listenable.merge([
      this.thresholdMsat,
      this.addressController,
    ]).addListener(() => this.errorMessage.value = null);
  }

  @override
  void dispose() {
    this.amountFocus.dispose();
    this.errorMessage.dispose();
    this.thresholdMsat.dispose();
    this.addressController.dispose();
    super.dispose();
  }

  String get address => this.addressController.text.trim();

  Future<void> onPasteTap() async {
    final text = await LxClipboard.getText();
    if (!this.mounted || text == null || text.isEmpty) return;
    this.setAddress(text);
  }

  Future<void> onScanTap() async {
    final String? text = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) =>
            QrScanner(onScan: (text) async => Navigator.of(context).pop(text)),
      ),
    );
    if (!this.mounted || text == null) return;
    this.setAddress(text);
  }

  /// Fills in the address from a pasted or scanned address or payment URI.
  void setAddress(String text) {
    final address = this.parseAddress(text);
    if (address == null) {
      this.errorMessage.value = const ErrorMessage(
        title: "No on-chain address found",
      );
      return;
    }
    this.errorMessage.value = null;
    this.addressController.text = address;
  }

  String? parseAddress(String text) =>
      form.parseOnchainAddress(network: this.widget.network, text: text);

  Future<void> onSave() async {
    final userSettingsService = this.widget.userSettingsService;
    if (userSettingsService.isUpdating.value) return;
    this.errorMessage.value = null;

    final amountInput = this.amountKey.currentState!;
    final msat = amountInput.msat.value;
    if (!amountInput.validate() || msat == null) {
      this.amountFocus.requestFocus();
      return;
    }

    // The field may hold a whole payment URI, pasted from the keyboard.
    final address = this.parseAddress(this.address);
    if (address == null) {
      this.errorMessage.value = const ErrorMessage(
        title: "Enter an on-chain address",
      );
      return;
    }

    final res = await userSettingsService.update(
      autoWithdrawAddress: address,
      autoWithdrawPaused: this.widget.unpauseOnSave ? false : null,
      autoWithdrawThresholdSats: msat ~/ 1000,
    );
    if (!this.mounted) return;

    switch (res) {
      case Ok():
        _popIfCurrent(this.context);
      case Err(:final err):
        this.errorMessage.value = ErrorMessage(title: "Error", message: err);
    }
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
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                HeadingText(text: "Auto-withdraw"),
                SubheadingText(text: "Sweep your funds on-chain daily"),
              ],
            ),
          ),
          const SizedBox(height: Space.s650),

          // Threshold
          PaymentAmountInput(
            key: this.amountKey,
            allowEmpty: false,
            allowZero: true,
            fiatRates: this.widget.fiatRates,
            initialFiatCurrency: this.widget.fiatRate?.fiat,
            lockCurrency: true,
            focusNode: this.amountFocus,
            initialMsatValue: this.initialThresholdMsat,
            validate: ({required int msat}) => (msat < minThresholdSats * 1000)
                ? Err("Must be at least ${_formatSats(minThresholdSats)}")
                : const Ok(()),
            onMsatAmountChanged: (msat) => this.thresholdMsat.value = msat,
            onEditingComplete: this.onSave,
          ),

          // Address
          Padding(
            padding: const EdgeInsets.only(top: Space.s200, left: Space.s400),
            child: Text(
              "Send to",
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size200,
                color: LxColors.grey550,
              ),
            ),
          ),
          _AddressField(
            controller: this.addressController,
            onPasteTap: this.onPasteTap,
            onScanTap: this.onScanTap,
          ),

          // Summary
          const SizedBox(height: Space.s600),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: cardPad),
            child: ListenableBuilder(
              listenable: Listenable.merge([
                this.thresholdMsat,
                this.addressController,
              ]),
              builder: (context, _) => _AutoWithdrawSummary(
                thresholdSats: (this.thresholdMsat.value ?? 0) ~/ 1000,
                address: this.address,
              ),
            ),
          ),

          // Error
          Padding(
            padding: const EdgeInsets.only(top: Space.s400),
            child: ValueListenableBuilder(
              valueListenable: this.errorMessage,
              builder: (context, errorMessage, _) =>
                  ErrorMessageSection(errorMessage, bodyPadding: Space.s400),
            ),
          ),
        ],
        bottom: Padding(
          padding: const EdgeInsets.only(top: Space.s500),
          child: ValueListenableBuilder(
            valueListenable: this.widget.userSettingsService.isUpdating,
            builder: (context, isUpdating, _) => SizedBox(
              width: double.infinity,
              child: LxFilledButton.strong(
                label: const Text("Save"),
                onTap: isUpdating ? null : this.onSave,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// An on-chain address field in an [InfoCard], with paste and scan buttons.
class _AddressField extends StatelessWidget {
  const _AddressField({
    required this.controller,
    required this.onPasteTap,
    required this.onScanTap,
  });

  final TextEditingController controller;
  final VoidCallback onPasteTap;
  final VoidCallback onScanTap;

  @override
  Widget build(BuildContext context) => InfoCard(
    children: [
      Padding(
        padding: const EdgeInsets.only(
          left: Space.s400,
          right: Space.s200,
          top: Space.s100,
          bottom: Space.s100,
        ),
        child: Row(
          children: [
            Expanded(
              child: TextField(
                controller: this.controller,
                minLines: 1,
                maxLines: null,
                keyboardType: TextInputType.visiblePassword,
                textInputAction: TextInputAction.done,
                autocorrect: false,
                enableSuggestions: false,
                style: const TextStyle(fontSize: Fonts.size300),
                decoration: const InputDecoration.collapsed(
                  hintText: "On-chain address",
                  hintStyle: TextStyle(color: LxColors.fgTertiary),
                ),
              ),
            ),
            const SizedBox(width: Space.s200),
            IconButton(
              onPressed: this.onPasteTap,
              visualDensity: VisualDensity.compact,
              icon: const Icon(
                LxIcons.paste,
                size: Fonts.size500,
                color: LxColors.fgSecondary,
              ),
            ),
            IconButton(
              onPressed: this.onScanTap,
              visualDensity: VisualDensity.compact,
              icon: const Icon(
                LxIcons.scan,
                size: Fonts.size500,
                color: LxColors.fgSecondary,
              ),
            ),
          ],
        ),
      ),
    ],
  );
}

/// The auto-withdraw setting as a sentence, e.g. "Above 1,000,000 sats, send
/// everything to bc1qxy2k…hx0wlh."
class _AutoWithdrawSummary extends StatelessWidget {
  const _AutoWithdrawSummary({
    required this.thresholdSats,
    required this.address,
  });

  final int thresholdSats;

  /// Empty until the user enters one.
  final String address;

  @override
  Widget build(BuildContext context) {
    final style = Fonts.fontUI.copyWith(
      fontSize: Fonts.size200,
      height: 1.45,
      color: LxColors.grey550,
      letterSpacing: -0.1,
    );
    final valueStyle = style.copyWith(
      color: LxColors.fgSecondary,
      fontVariations: [Fonts.weightMedium],
    );

    // Non-breaking spaces keep each value on one line, and word joiners keep
    // the address from breaking at its ellipsis.
    final amount = _formatSats(this.thresholdSats).replaceAll(" ", "\u00a0");
    final address = this.address;
    final destination = address.isEmpty
        ? const TextSpan(text: "your address")
        : TextSpan(
            text: address_format
                .ellipsizeBtcAddress(address)
                .replaceAll("…", "\u2060…\u2060"),
            style: valueStyle,
          );
    final spans = [
      const TextSpan(text: "Above "),
      TextSpan(text: amount, style: valueStyle),
      const TextSpan(text: ", send everything to "),
      destination,
      const TextSpan(text: "."),
    ];
    return BalancedText(TextSpan(style: style, children: spans));
  }
}

/// Closes the page after a save, unless the user already tapped back. The page
/// stays mounted while it animates out, so a second pop would close the page
/// below it too.
void _popIfCurrent(BuildContext context) {
  final isCurrent = ModalRoute.of(context)?.isCurrent ?? false;
  if (isCurrent) unawaited(Navigator.of(context).maybePop());
}

/// An amount in sats, e.g. "1,000,000 sats".
String _formatSats(int sats) =>
    "${currency_format.formatSatsAmount(sats, bitcoinSymbol: false)} sats";
