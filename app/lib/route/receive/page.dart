/// Receive payment page.
library;

import 'dart:async' show Completer, unawaited;
import 'dart:math' show min;

import 'package:app_rs_dart/ffi/api.dart'
    show CreateInvoiceRequest, CreateOfferRequest, FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/app.dart' show AppHandle;
import 'package:app_rs_dart/ffi/settings.dart' show OnboardingStatus, Settings;
import 'package:app_rs_dart/ffi/types.dart'
    show Invoice, Offer, PaymentKind_Invoice;
import 'package:flutter/cupertino.dart' show CupertinoScrollBehavior;
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lexeapp/address_format.dart' as address_format;
import 'package:lexeapp/app_data.dart' show LxAppData;
import 'package:lexeapp/clipboard.dart' show LxClipboard;
import 'package:lexeapp/components.dart'
    show
        CarouselIndicatorsAndButtons,
        FilledTextPlaceholder,
        HeadingText,
        LxBackButton,
        LxFilledButton,
        PaymentNoteInput,
        PaymentQrCard,
        ScrollableSinglePageBody,
        SubheadingText,
        VoidContextCallback;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput, PaymentAmountInputState;
import 'package:lexeapp/feature_flags.dart' show FeatureFlags;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/receive/state.dart'
    show
        AmountDescription,
        BtcAddrInputs,
        BtcAddrKind,
        LnInvoiceInputs,
        LnOfferInputs,
        PaymentOffer,
        PaymentOfferKind;
import 'package:lexeapp/route/uri/page.dart' show NeedUriPage;
import 'package:lexeapp/route/uri/state.dart' show NeedUriState, UriFlowResult;
import 'package:lexeapp/service/provision.dart' show ProvisionService;
import 'package:lexeapp/settings.dart' show LxSettings;
import 'package:lexeapp/share.dart' show LxShare;
import 'package:lexeapp/string_ext.dart';
import 'package:lexeapp/style.dart'
    show Fonts, LxColors, LxIcons, LxRadius, Space;

/// The viewport breakpoint at which we cap the inner page width and possibly
/// show multiple [PaymentOfferPage]s on-screen simultaneously.
const double maxViewportWidth = 450.0;

/// Each [PaymentOfferPage] should occupy at most this proportion of the screen
/// width. This value is chosen so that a sliver of the next/prev page is always
/// visible to hint to the user that they can swipe left/right.
const double targetPagePropWidth = 0.9;

/// The computed max width of a [PaymentOfferPage] on-screen. Ensure this is a
/// whole number.
const double maxPageWidth = targetPagePropWidth * maxViewportWidth;

/// The index of each [PaymentOfferPage] kind in the [PageView].
const int lnInvoicePageIdx = 0;
const int lnOfferPageIdx = 1;
const int btcPageIdx = 2;

class ReceivePaymentPage extends StatelessWidget {
  const ReceivePaymentPage({
    super.key,
    required this.app,
    required this.appData,
    required this.featureFlags,
    required this.provisionService,
    required this.fiatRate,
    required this.fiatRates,
    required this.settings,
    required this.uriFlowCtx,
    this.designInitialPageIdx,
    this.designInitialLightningType,
  });

  final AppHandle app;
  final LxAppData appData;
  final FeatureFlags featureFlags;
  final ProvisionService provisionService;

  /// Updating stream of fiat rates.
  final ValueListenable<FiatRate?> fiatRate;

  /// All fiat rates, for switching the amount input's currency.
  final ValueListenable<FiatRates?> fiatRates;

  /// User settings.
  final LxSettings settings;

  /// URI flow context, if the user chooses to input a URI
  final NeedUriState uriFlowCtx;

  /// (Design mode screenshot automation only) Initial page to show.
  final int? designInitialPageIdx;

  /// (Design mode screenshot automation only) Initial Lightning type to show.
  final PaymentOfferKind? designInitialLightningType;

  @override
  Widget build(BuildContext context) => ReceivePaymentPageInner(
    app: this.app,
    appData: this.appData,
    featureFlags: this.featureFlags,
    provisionService: this.provisionService,
    fiatRate: this.fiatRate,
    fiatRates: this.fiatRates,
    settings: this.settings,
    uriFlowCtx: this.uriFlowCtx,
    viewportWidth: MediaQuery.sizeOf(context).width,
    designInitialPageIdx: this.designInitialPageIdx,
    designInitialLightningType: this.designInitialLightningType,
  );
}

/// We need this extra intermediate "inner" widget so we can init the
/// [PageController] with a `viewportFraction` derived from the screen width.
class ReceivePaymentPageInner extends StatefulWidget {
  const ReceivePaymentPageInner({
    super.key,
    required this.app,
    required this.appData,
    required this.featureFlags,
    required this.provisionService,
    required this.fiatRate,
    required this.fiatRates,
    required this.settings,
    required this.uriFlowCtx,
    required this.viewportWidth,
    this.designInitialPageIdx,
    this.designInitialLightningType,
  });

  final AppHandle app;
  final LxAppData appData;
  final FeatureFlags featureFlags;
  final ProvisionService provisionService;
  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;
  final LxSettings settings;
  final NeedUriState uriFlowCtx;
  final double viewportWidth;

  final int? designInitialPageIdx;
  final PaymentOfferKind? designInitialLightningType;

  @override
  State<ReceivePaymentPageInner> createState() =>
      ReceivePaymentPageInnerState();
}

class ReceivePaymentPageInnerState extends State<ReceivePaymentPageInner> {
  /// Controls the [PageView].
  late PageController pageController = this.newPageController();

  /// Whether the peek hint animation is currently in progress.
  bool peekAnimationInProgress = false;

  /// Whether the peek animation can continue or was canceled.
  bool get canContinuePeekAnimation =>
      this.mounted &&
      this.peekAnimationInProgress &&
      this.pageController.hasClients;

  /// The current primary page on-screen.
  late final ValueNotifier<int> selectedPageIndex = ValueNotifier(
    this.widget.designInitialPageIdx ?? 0,
  );

  /// Which Lightning payment type is selected (invoice or offer).
  final ValueNotifier<PaymentOfferKind> selectedLightningType = ValueNotifier(
    PaymentOfferKind.lightningInvoice,
  );

  /// Inputs that determine when we should fetch a new lightning invoice.
  final ValueNotifier<LnInvoiceInputs> lnInvoiceInputs = ValueNotifier(
    const LnInvoiceInputs(amountSats: null, description: null),
  );

  /// Inputs that determine when we should fetch a new lightning offer.
  final ValueNotifier<LnOfferInputs> lnOfferInputs = ValueNotifier(
    const LnOfferInputs(minAmountSats: null, description: null),
  );

  /// Inputs that determine when we should fetch a new bitcoin address.
  final ValueNotifier<BtcAddrInputs> btcAddrInputs = ValueNotifier(
    const BtcAddrInputs(kind: BtcAddrKind.segwit),
  );

  /// Each page offer.
  final List<ValueNotifier<PaymentOffer>> paymentOffers = [
    ValueNotifier(
      const PaymentOffer.unloaded(kind: PaymentOfferKind.lightningInvoice),
    ),
    ValueNotifier(
      const PaymentOffer.unloaded(kind: PaymentOfferKind.lightningOffer),
    ),
    ValueNotifier(
      const PaymentOffer.unloaded(kind: PaymentOfferKind.btcAddress),
    ),
  ];

  @override
  void initState() {
    super.initState();

    final initialLightningType = this.widget.designInitialLightningType;
    if (initialLightningType != null) {
      this.selectedLightningType.value = initialLightningType;
    }

    // Kick us off by fetching an initial zero-amount invoice, offer, and btc
    // address.

    unawaited(this.doFetchLnInvoice());

    // Use the HBA offer as the default reusable offer. If not yet cached
    // (first-time provision), fall back to a generic offer and listen for
    // updates.
    final cachedOffer = this.widget.appData.humanBitcoinAddress.value?.offer;
    if (cachedOffer != null) {
      this.lnOfferPaymentOffer().value = PaymentOffer.fromOffer(
        offer: cachedOffer,
      );

      // Set our ValueNotifier to the initial value, otherwise listeners
      // won't trigger when the user clears the preset fields
      this.lnOfferInputs.value = LnOfferInputs(
        minAmountSats: this.lnOfferPaymentOffer().value.amountSats,
        description: this.lnOfferPaymentOffer().value.description,
      );
    } else {
      unawaited(this.doFetchLnOffer());
      this.widget.appData.humanBitcoinAddress.addListener(this.onHbaUpdated);
    }

    unawaited(this.doFetchBtc());

    // Fetch a new lightning invoice when its inputs change.
    this.lnInvoiceInputs.addListener(this.doFetchLnInvoice);

    // Fetch a new lightning offer when its inputs change.
    this.lnOfferInputs.addListener(this.doFetchLnOffer);

    // Fetch a new btc address when certain BTC inputs change.
    this.btcAddrInputs.addListener(this.doFetchBtc);

    // Schedule the peek hint animation if the user hasn't seen it yet.
    this.maybeSchedulePeekHint();
  }

  /// Schedule a subtle "peek" animation to hint that the carousel has multiple
  /// pages (BTC address). Only runs once per user.
  void maybeSchedulePeekHint() {
    // Skip if user has already seen the hint.
    final onboardingStatus = this.widget.settings.onboardingStatus.value;
    if (onboardingStatus?.hasSeenReceiveHint == true) return;

    // Schedule the peek animation after a delay to let the page settle.
    Future.delayed(const Duration(milliseconds: 1500), () async {
      if (!this.mounted) return;

      await this.waitForAddressAndInvoiceLoaded();
      if (!this.mounted) return;

      // Mark as seen immediately to prevent re-triggering.
      this.markReceiveHintSeen();

      await this.playPeekAnimation();
    });
  }

  /// Wait until both the Lightning invoice and BTC address are loaded.
  /// NOTE: Needed for slow connections where data may not be ready immediately.
  Future<void> waitForAddressAndInvoiceLoaded() async {
    final lnInvoice = this.lnInvoicePaymentOffer();
    final btcAddress = this.btcPaymentOffer();

    // Check if already loaded.
    if (lnInvoice.value.code != null && btcAddress.value.code != null) {
      return;
    }

    // Wait for both to be loaded.
    final completer = Completer<void>();

    void checkLoaded() {
      if (lnInvoice.value.code != null && btcAddress.value.code != null) {
        lnInvoice.removeListener(checkLoaded);
        btcAddress.removeListener(checkLoaded);
        if (!completer.isCompleted) {
          completer.complete();
        }
      }
    }

    lnInvoice.addListener(checkLoaded);
    btcAddress.addListener(checkLoaded);

    // Check again in case they loaded between the initial check and adding
    // listeners.
    checkLoaded();

    await completer.future;
  }

  /// Play a subtle peek animation: shift carousel to reveal more of the BTC
  /// page, bounce twice, then return to original position.
  Future<void> playPeekAnimation() async {
    // Only animate if we're still on the first page and controller is attached.
    if (!this.mounted || !this.pageController.hasClients) return;
    if (this.selectedPageIndex.value != 0) return;

    this.peekAnimationInProgress = true;

    // Calculate peek offset: ~90 pixels to the right (revealing BTC page).
    final currentOffset = this.pageController.offset;
    final peekOffset = currentOffset + 90.0;

    // Bounce twice to draw attention.
    for (var i = 0; i < 2; i++) {
      if (!this.canContinuePeekAnimation) return;

      // Animate to peek position with pause at end.
      // Interval(0.0, 0.8): animate 0-400ms, hold 400-500ms.
      await this.pageController.animateTo(
        peekOffset,
        duration: const Duration(milliseconds: 500),
        curve: const Interval(0.0, 0.8, curve: Curves.easeOut),
      );

      if (!this.canContinuePeekAnimation) return;

      // Animate back to original position with pause at end.
      // Interval(0.0, 0.8): animate 0-400ms, hold 400-800ms.
      await this.pageController.animateTo(
        currentOffset,
        duration: const Duration(milliseconds: 800),
        curve: const Interval(0.0, 0.5, curve: Curves.easeOut),
      );
    }

    this.peekAnimationInProgress = false;
  }

  /// Mark the receive hint as seen in settings.
  void markReceiveHintSeen() {
    this.widget.settings.update(
      const Settings(
        onboardingStatus: OnboardingStatus(hasSeenReceiveHint: true),
      ),
    );
  }

  @override
  void dispose() {
    // Cancel any in-progress peek animation before disposing the controller.
    this.peekAnimationInProgress = false;

    // Remove HBA listener if still attached.
    this.widget.appData.humanBitcoinAddress.removeListener(this.onHbaUpdated);

    this.pageController.dispose();
    this.selectedPageIndex.dispose();
    this.selectedLightningType.dispose();

    this.lnInvoiceInputs.dispose();
    this.lnOfferInputs.dispose();
    this.btcAddrInputs.dispose();

    for (final paymentOffer in this.paymentOffers) {
      paymentOffer.dispose();
    }

    super.dispose();
  }

  @override
  void didUpdateWidget(ReceivePaymentPageInner oldWidget) {
    super.didUpdateWidget(oldWidget);

    // We need to rebuild the [PageController] when the window resizes.
    if (this.widget.viewportWidth != oldWidget.viewportWidth) {
      final oldController = this.pageController;
      this.pageController = this.newPageController();
      oldController.dispose();
    }
  }

  /// Create a new inner [PageController] for the carousel of [PaymentOfferPage]s.
  PageController newPageController() => PageController(
    initialPage: this.selectedPageIndex.value,
    // Use at most `targetPagePropWidth` of the screen width to ensure
    // we always show a small sliver of the next page.
    viewportFraction: min(
      targetPagePropWidth,
      maxPageWidth / this.widget.viewportWidth,
    ),
  );

  ValueNotifier<PaymentOffer> currentPaymentOffer() =>
      this.paymentOffers[this.selectedPageIndex.value];

  ValueNotifier<PaymentOffer> lnInvoicePaymentOffer() =>
      this.paymentOffers[lnInvoicePageIdx];
  ValueNotifier<PaymentOffer> lnOfferPaymentOffer() =>
      this.paymentOffers[lnOfferPageIdx];
  ValueNotifier<PaymentOffer> btcPaymentOffer() =>
      this.paymentOffers[btcPageIdx];

  /// Called when the cached HBA is updated (e.g., after first-time provision).
  /// Updates the reusable offer UI with the HBA offer.
  void onHbaUpdated() {
    final offer = this.widget.appData.humanBitcoinAddress.value?.offer;
    if (offer == null) return;

    this.lnOfferPaymentOffer().value = PaymentOffer.fromOffer(offer: offer);

    // Remove listener since we only need the first update.
    this.widget.appData.humanBitcoinAddress.removeListener(this.onHbaUpdated);
  }

  /// Fetch a bitcoin address for the given [BtcAddrInputs] and return a
  /// full [PaymentOffer].
  Future<PaymentOffer?> fetchBtc(BtcAddrInputs inputs) async {
    // TODO(phlip9): actually add ability to fetch a taproot address
    // assert(btcKind != PaymentOfferKind.btcTaproot);

    info("ReceivePaymentPage: fetchBtc: inputs: $inputs");

    final result = await Result.tryFfiAsync(
      this.widget.app.getNextUnusedAddress,
    );

    final String address;
    switch (result) {
      case Err(:final err):
        // TODO(phlip9): error display
        error(
          "ReceivePaymentPage: fetchBtc: failed to getNextUnusedAddress: $err",
        );
        return null;

      case Ok(:final ok):
        address = ok;
        info("ReceivePaymentPage: fetchBtc: getNextUnusedAddress => done");
    }

    return PaymentOffer(
      kind: PaymentOfferKind.btcAddress,
      code: address,
      amountSats: null,
      description: null,
      expiresAt: null,
    );
  }

  Future<void> doFetchBtc() async {
    final inputs = this.btcAddrInputs.value;
    final btcPaymentOffer = this.btcPaymentOffer();
    final prev = btcPaymentOffer.value;

    // The user can tap on "Receive" quickly, before their node is connected
    // and initial provision completes. Wait until then to fetch. If we've
    // already provisioned this session then this does nothing.
    await this.widget.provisionService.waitUntilProvisioned();
    if (!this.mounted) return;

    final offer = await this.fetchBtc(inputs);

    // Canceled / navigated away => ignore
    if (!this.mounted) return;

    // Error => ignore (TODO(phlip9): handle)
    if (offer == null) return;

    // Stale request => ignore
    if (prev != btcPaymentOffer.value) {
      info("ReceivePaymentPage: doFetchBtc: stale request, ignoring response");
      return;
    }

    // Everything's good -> update our current BTC page offer
    btcPaymentOffer.value = offer;
  }

  /// When the user hits the refresh button, we fetch a new invoice. Keep the
  /// amount and description set in the UI.
  Future<void> doRefreshLnInvoice() async {
    // Reset invoice
    final lnInvoicePaymentOffer = this.lnInvoicePaymentOffer();
    final prev = lnInvoicePaymentOffer.value;
    lnInvoicePaymentOffer.value = prev.resetForRefresh();

    // Fetch new invoice w/ same inputs
    await this.doFetchLnInvoice();
  }

  Future<void> doFetchLnInvoice() async {
    final inputs = this.lnInvoiceInputs.value;
    final lnInvoicePaymentOffer = this.lnInvoicePaymentOffer();
    final prev = lnInvoicePaymentOffer.value;

    // The user can tap on "Receive" quickly, before their node is connected
    // and initial provision completes. Wait until then to fetch. If we've
    // already provisioned this session then this does nothing.
    await this.widget.provisionService.waitUntilProvisioned();
    if (!this.mounted) return;

    final invoice = await this.fetchLnInvoice(inputs);

    // Canceled / navigated away => ignore
    if (!this.mounted) return;

    // Error => ignore (TODO(phlip9): handle)
    if (invoice == null) return;

    // Stale request => ignore
    if (prev != lnInvoicePaymentOffer.value) {
      info(
        "ReceivePaymentPage: doFetchLnInvoice: stale request, ignoring response",
      );
      return;
    }

    // Everything's good -> update our current LN page offer
    lnInvoicePaymentOffer.value = invoice;
  }

  /// Fetch the Lightning invoice for the given inputs.
  Future<PaymentOffer?> fetchLnInvoice(LnInvoiceInputs inputs) async {
    final req = CreateInvoiceRequest(
      expirySecs: 24 * 60 * 60,
      amountSats: inputs.amountSats,
      description: inputs.description,
      kind: const PaymentKind_Invoice(),
    );

    info("ReceivePaymentPage: fetchLnInvoice: inputs: $inputs");

    final result = await Result.tryFfiAsync(
      () => this.widget.app.createInvoice(req: req),
    );

    final Invoice invoice;
    switch (result) {
      case Err(:final err):
        // TODO(phlip9): error display
        error(
          "ReceivePaymentPage: doFetchLnInvoice: failed to create invoice: $err",
        );
        return null;

      case Ok(:final ok):
        invoice = ok.invoice;
        info("ReceivePaymentPage: doFetchLnInvoice: createInvoice => done");
    }

    return PaymentOffer(
      kind: PaymentOfferKind.lightningInvoice,
      code: invoice.string,
      amountSats: invoice.amountSats,
      description: invoice.description,
      expiresAt: DateTime.fromMillisecondsSinceEpoch(invoice.expiresAt),
    );
  }

  Future<void> doFetchLnOffer() async {
    final inputs = this.lnOfferInputs.value;
    final lnOfferPaymentOffer = this.lnOfferPaymentOffer();
    final prev = lnOfferPaymentOffer.value;

    // The user can tap on "Receive" quickly, before their node is connected
    // and initial provision completes. Wait until then to fetch. If we've
    // already provisioned this session then this does nothing.
    await this.widget.provisionService.waitUntilProvisioned();
    if (!this.mounted) return;

    final offer = await this.fetchLnOffer(inputs);

    // Canceled / navigated away => ignore
    if (!this.mounted) return;

    // Error => ignore (TODO(phlip9): handle)
    if (offer == null) return;

    // Stale request => ignore
    if (prev != lnOfferPaymentOffer.value) {
      info(
        "ReceivePaymentPage: doFetchLnOffer: stale request, ignoring response",
      );
      return;
    }

    // Everything's good -> update our current LN page offer
    lnOfferPaymentOffer.value = offer;
  }

  /// Fetch the Lightning offer for the given inputs.
  Future<PaymentOffer?> fetchLnOffer(LnOfferInputs inputs) async {
    final req = CreateOfferRequest(
      expirySecs: null,
      minAmountSats: inputs.minAmountSats,
      description: inputs.description,
    );

    info("ReceivePaymentPage: fetchLnOffer: inputs: $inputs");

    final result = await Result.tryFfiAsync(
      () => this.widget.app.createOffer(req: req),
    );

    final Offer offer;
    switch (result) {
      case Err(:final err):
        // TODO(phlip9): error display
        error(
          "ReceivePaymentPage: fetchLnOffer: failed to create offer: $err,"
          " req: { minAmountSats: ${req.minAmountSats}, exp: ${req.expirySecs} }",
        );
        return null;

      case Ok(:final ok):
        offer = ok.offer;
        info("ReceivePaymentPage: fetchLnOffer: createOffer => done");
    }

    final expiresAt = offer.expiresAt;

    return PaymentOffer(
      kind: PaymentOfferKind.lightningOffer,
      code: offer.string,
      amountSats: offer.minAmountSats,
      description: offer.description,
      expiresAt: (expiresAt != null)
          ? DateTime.fromMillisecondsSinceEpoch(expiresAt)
          : null,
    );
  }

  // /// Open the [ReceiveSettingsBottomSheet] for the user to modify the current
  // /// page's receive offer settings.
  // Future<void> openSettingsBottomSheet(BuildContext context) async {
  //   final PaymentOfferKind? kind = await showModalBottomSheet<PaymentOfferKind>(
  //     backgroundColor: LxColors.background,
  //     elevation: 0.0,
  //     clipBehavior: Clip.hardEdge,
  //     enableDrag: true,
  //     isDismissible: true,
  //     isScrollControlled: true,
  //     context: context,
  //     builder: (context) => ReceiveSettingsBottomSheet(
  //       kind: this.currentOffer().value.kind,
  //     ),
  //   );
  //
  //   if (!this.mounted || kind == null) return;
  //
  //   final offerNotifier = this.currentOffer();
  //   final prevOffer = offerNotifier.value;
  //   offerNotifier.value = PaymentOffer(
  //     amountSats: prevOffer.amountSats,
  //     description: prevOffer.description,
  //     // Update these fields. We'll unset the code to prevent accidentally
  //     // scanning the old QR and indicate that the new QR is loading.
  //     kind: kind,
  //     code: null,
  //     expiresAt: null,
  //   );
  //
  //   final pageIdx = this.selectedPageIndex.value;
  //   final prevInputs = this.paymentOfferInputs.value;
  //   this.paymentOfferInputs.value = PaymentOfferInputs(
  //     // Update the new desired offer kind for the current page.
  //     kindByPage: (pageIdx == 0)
  //         ? ([kind, prevInputs.kindByPage[1]])
  //         : ([prevInputs.kindByPage[0], kind]),
  //     amountSats: prevInputs.amountSats,
  //     description: prevInputs.description,
  //   );
  // }

  Future<void> openUriPage() async {
    final UriFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => NeedUriPage(
          uriFlowCtx: this.widget.uriFlowCtx,
          startNewFlow: false,
          expectClaimFlow: true,
        ),
      ),
    );
    if (!this.mounted || flowResult == null) return;

    await Navigator.of(this.context).maybePop(flowResult);
  }

  // Open an edit page when we press a "+ Amount" or "Edit" button for the given
  // page.
  Future<void> openEditPage(PaymentOfferKind kind) async {
    switch (kind) {
      case PaymentOfferKind.lightningInvoice:
        await this.openEditLnInvoicePage();
        return;
      case PaymentOfferKind.lightningOffer:
        await this.openEditLnOfferPage();
        return;
      // Other kinds don't support editing amount/description yet.
      default:
        return;
    }
  }

  Future<void> openEditLnInvoicePage() async {
    final prevInvoice = this.lnInvoiceInputs.value;
    final prev = AmountDescription(
      amountSats: prevInvoice.amountSats,
      description: prevInvoice.description,
    );

    final AmountDescription? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_) => ReceiveInvoicePaymentEditPage(
          prev: prev,
          fiatRate: this.widget.fiatRate,
          fiatRates: this.widget.fiatRates,
        ),
      ),
    );

    if (!this.mounted || flowResult == null || flowResult == prev) return;

    // Clear LN invoice code so it's clear we're fetching a new one.
    final lnInvoicePaymentOffer = this.lnInvoicePaymentOffer();
    final lnInvoice = lnInvoicePaymentOffer.value;
    lnInvoicePaymentOffer.value = PaymentOffer(
      kind: lnInvoice.kind,
      code: null,
      expiresAt: null,
      amountSats: flowResult.amountSats,
      description: flowResult.description,
    );

    // Update inputs to fetch new invoice.
    final inputs = LnInvoiceInputs(
      amountSats: flowResult.amountSats,
      description: flowResult.description,
    );
    this.lnInvoiceInputs.value = inputs;
  }

  Future<void> openEditLnOfferPage() async {
    final prevOfferInputs = this.lnOfferInputs.value;
    final currentOffer = this.lnOfferPaymentOffer().value;
    final prev = AmountDescription(
      amountSats: prevOfferInputs.minAmountSats ?? currentOffer.amountSats,
      description: prevOfferInputs.description ?? currentOffer.description,
    );

    final AmountDescription? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_) => ReceiveOfferPaymentEditPage(prev: prev),
      ),
    );

    if (!this.mounted || flowResult == null || flowResult == prev) return;

    // Clear LN offer code so it's clear we're fetching a new one.
    final lnOfferPaymentOffer = this.lnOfferPaymentOffer();
    final lnOffer = lnOfferPaymentOffer.value;
    lnOfferPaymentOffer.value = PaymentOffer(
      kind: lnOffer.kind,
      code: null,
      expiresAt: null,
      amountSats: flowResult.amountSats,
      description: flowResult.description,
    );

    // Update inputs to fetch new offer.
    final inputs = LnOfferInputs(
      minAmountSats: flowResult.amountSats,
      description: flowResult.description,
    );
    this.lnOfferInputs.value = inputs;
  }

  /// Build the PageView children.
  List<Widget> _buildPageViewChildren() {
    final btcPage = ValueListenableBuilder(
      valueListenable: this.btcPaymentOffer(),
      builder: (context, offer, _) => PaymentOfferPage(
        paymentOffer: offer,
        fiatRate: this.widget.fiatRate,
        openSetAmountPage: () => this.openEditPage(offer.kind),
        refreshPaymentOffer: null,
      ),
    );

    // Lightning page with toggle to switch between invoice and offer
    final lightningPage = ValueListenableBuilder(
      valueListenable: this.selectedLightningType,
      builder: (context, selectedType, _) {
        final isInvoice = selectedType == PaymentOfferKind.lightningInvoice;
        final offerNotifier = isInvoice
            ? this.lnInvoicePaymentOffer()
            : this.lnOfferPaymentOffer();

        return ValueListenableBuilder(
          valueListenable: offerNotifier,
          builder: (context, offer, _) => PaymentOfferPage(
            paymentOffer: offer,
            fiatRate: this.widget.fiatRate,
            openSetAmountPage: () => this.openEditPage(offer.kind),
            refreshPaymentOffer: isInvoice ? this.doRefreshLnInvoice : null,
            toggleWidget: LightningTypeToggle(
              selected: selectedType,
              onChanged: (newType) {
                this.selectedLightningType.value = newType;
              },
            ),
          ),
        );
      },
    );

    return [lightningPage, btcPage];
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
        title: const Text(
          "Receive",
          // "Receive payment",
          style: TextStyle(
            color: LxColors.foreground,
            fontSize: Fonts.size500,
            fontVariations: [Fonts.weightMedium],
            letterSpacing: -0.5,
            height: 1.0,
          ),
        ),
        actions: [
          IconButton(
            onPressed: this.openUriPage,
            icon: const Icon(LxIcons.enterText, weight: LxIcons.weightNormal),
          ),
          const SizedBox(width: Space.appBarTrailingPadding),
        ],
      ),
      body: ScrollableSinglePageBody(
        padding: EdgeInsets.zero,
        useFullWidth: true,
        body: [
          // Payment offer pages (LN invoice, BTC address)
          Padding(
            padding: const EdgeInsets.only(top: Space.s200, bottom: Space.s400),
            child: SizedBox(
              height: 660.0,
              // height: 575.0,
              child: PageView(
                controller: this.pageController,
                clipBehavior: Clip.none,
                scrollBehavior: const CupertinoScrollBehavior(),
                padEnds: true,
                allowImplicitScrolling: false,
                onPageChanged: (pageIdx) {
                  if (!this.mounted) return;
                  this.selectedPageIndex.value = pageIdx;

                  // Cancel peek animation if user manually swiped.
                  this.peekAnimationInProgress = false;
                },
                children: this._buildPageViewChildren(),
              ),
            ),
          ),
        ],
        bottom: Padding(
          padding: const EdgeInsets.symmetric(horizontal: Space.s600),
          child: CarouselIndicatorsAndButtons(
            numPages: 2,
            selectedPageIndex: this.selectedPageIndex,
            onTapPrev: () => unawaited(
              this.pageController.previousPage(
                duration: const Duration(milliseconds: 500),
                curve: Curves.ease,
              ),
            ),
            onTapNext: () => unawaited(
              this.pageController.nextPage(
                duration: const Duration(milliseconds: 500),
                curve: Curves.ease,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class PaymentOfferPage extends StatelessWidget {
  const PaymentOfferPage({
    super.key,
    required this.paymentOffer,
    required this.fiatRate,
    required this.openSetAmountPage,
    required this.refreshPaymentOffer,
    this.toggleWidget,
  });

  final PaymentOffer paymentOffer;
  final ValueListenable<FiatRate?> fiatRate;

  final VoidCallback openSetAmountPage;
  final VoidCallback? refreshPaymentOffer;

  /// Optional toggle widget to switch between Lightning types.
  final Widget? toggleWidget;

  void onTapSetAmount() {
    this.openSetAmountPage();
  }

  void onTapEdit() {
    this.openSetAmountPage();
  }

  /// Copy the current page's offer code to the user clipboard.
  void onTapCopy(BuildContext context) {
    final code = this.paymentOffer.code;
    if (code == null) return;
    unawaited(LxClipboard.copyTextWithFeedback(context, code));
  }

  /// Try sharing the payment URI.
  Future<void> onTapShare(BuildContext context) async {
    final uri = this.paymentOffer.uri();
    if (uri == null) return;

    await LxShare.sharePaymentUri(context, uri);
  }

  @override
  Widget build(BuildContext context) {
    final code = this.paymentOffer.code;
    // final code = null;
    // final code = "lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r";
    // final code =
    //     "lno1pqps7sjqpgtyzm3qv4uxzmtsd3jjqer9wd3hy6tsw35k7msjzfpy7nz5yqcnygrfdej82um5wf5k2uckyypwa3eyt44h6txtxquqh7lz5djge4afgfjn7k4rgrkuag0jsd5xvxg";
    // final code = "lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r";
    // final code = "bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl";

    final uri = this.paymentOffer.uri();
    // final uri = null;
    // final uri = "lightning:lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r";
    // final uri =
    //     "lightning:lno1pqps7sjqpgtyzm3qv4uxzmtsd3jjqer9wd3hy6tsw35k7msjzfpy7nz5yqcnygrfdej82um5wf5k2uckyypwa3eyt44h6txtxquqh7lz5djge4afgfjn7k4rgrkuag0jsd5xvxg";
    // final uri = "lightning:lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r";
    // final uri = "bitcoin:bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl";

    final amountSats = this.paymentOffer.amountSats;
    // final amountSats = 5300;
    // final amountSats = null;

    final description = this.paymentOffer.description;
    // final description = "the rice house 🍕";
    // final description = null;

    final isInvoice =
        this.paymentOffer.kind == PaymentOfferKind.lightningInvoice;
    final isOffer = this.paymentOffer.kind == PaymentOfferKind.lightningOffer;
    final isEditable = isInvoice || isOffer;

    final String? warningStr = this.paymentOffer.warningStr();

    return Container(
      margin: const EdgeInsets.symmetric(horizontal: Space.s200),
      constraints: const BoxConstraints(maxWidth: 350.0),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.start,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // Offer kind title + info line
          Padding(
            padding: const EdgeInsets.fromLTRB(
              Space.s450,
              Space.s0,
              Space.s450,
              Space.s400,
            ),
            child: Column(
              mainAxisAlignment: MainAxisAlignment.start,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  this.paymentOffer.titleStr(),
                  style: const TextStyle(
                    color: LxColors.foreground,
                    fontSize: Fonts.size300,
                    fontVariations: [Fonts.weightMedium],
                    letterSpacing: -0.25,
                    height: 1.5,
                  ),
                ),
                Text(
                  this.paymentOffer.subtitleStr(),
                  style: const TextStyle(
                    color: LxColors.grey600,
                    fontSize: Fonts.size100,
                    height: 1.2,
                  ),
                ),
              ],
            ),
          ),

          // Card
          PaymentQrCard(
            uri: uri?.toString(),
            code: code,
            onCopy: () => this.onTapCopy(context),
            fiatRate: this.fiatRate,
            amountSats: amountSats,
            description: description,
            onEdit: isEditable ? this.onTapEdit : null,
          ),
          const SizedBox(height: Space.s400),

          // Toggle button (only for Lightning with BOLT12 enabled)
          if (this.toggleWidget != null)
            Padding(
              padding: const EdgeInsets.only(
                left: Space.s450,
                right: Space.s450,
                bottom: Space.s400,
              ),
              child: this.toggleWidget!,
            ),

          // Under-card section

          // Warning/info block (hidden when toggle is shown)
          // TODO(a-mpch): after bolt12 is live, remove the warning str.
          if (warningStr != null && this.toggleWidget == null)
            Padding(
              padding: const EdgeInsets.only(
                left: Space.s450,
                right: Space.s200,
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Text.rich(
                      TextSpan(
                        children: [
                          TextSpan(text: warningStr),

                          // // Zero-conf ()
                          // TextSpan(text: "Receiving more than "),
                          // TextSpan(
                          //   text: "150,000 sats",
                          //   style: TextStyle(
                          //     fontVariations: [Fonts.weightSemiBold],
                          //   ),
                          // ),
                          // TextSpan(text: " will incur an initial setup fee of "),
                          // TextSpan(
                          //   text: "2,500 sats",
                          //   style: TextStyle(
                          //     fontVariations: [Fonts.weightSemiBold],
                          //   ),
                          // ),
                          // TextSpan(text: "."),
                        ],
                      ),
                      style: const TextStyle(
                        color: LxColors.grey550,
                        fontSize: Fonts.size100,
                        // letterSpacing: -0.2,
                      ),
                    ),
                  ),
                ],
              ),
            ),

          // Push elements outside page to bottom
          const Expanded(child: Center()),

          // Bottom action buttons
          Padding(
            padding: const EdgeInsets.only(top: Space.s300),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                // Copy code
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: Space.s200),
                  child: FilledButton(
                    onPressed: () => this.onTapCopy(context),
                    child: const Icon(LxIcons.copy),
                  ),
                ),

                // Share payment URI (w/ share code fallback)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: Space.s200),
                  child: Builder(
                    // Use an extra Builder layer so the `sharePositionOrigin`
                    // is around just this button.
                    builder: (context) => FilledButton(
                      onPressed: () => this.onTapShare(context),
                      child: const Icon(LxIcons.share),
                    ),
                  ),
                ),

                // Refresh
                if (this.refreshPaymentOffer != null)
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: Space.s200),
                    child: FilledButton(
                      onPressed: this.refreshPaymentOffer,
                      child: const Icon(LxIcons.refresh),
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

/// Rounded card styling.
class CardBox extends StatelessWidget {
  const CardBox({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => Container(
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
    child: this.child,
  );
}

/// The button at the top of the PaymentOfferPage that copies the code to the
/// clipboard. Displays a loading placeholder if the code is not yet available.
class CopyCodeButtonOrPlaceholder extends StatelessWidget {
  const CopyCodeButtonOrPlaceholder({
    super.key,
    this.code,
    required this.onTapCopy,
  });

  final String? code;
  final VoidContextCallback onTapCopy;

  @override
  Widget build(BuildContext context) {
    const double buttonWidth = Space.s950;
    const double buttonHeight = Space.s600;
    const double buttonPadHoriz = Space.s300;

    const double fontSize = Fonts.size100;
    const Color fontColor = LxColors.grey550;

    final code = this.code;

    // raw code string + copy button
    if (code != null) {
      // align text with QR code
      return Transform.translate(
        offset: const Offset(-buttonPadHoriz, Space.s0),
        child: TextButton.icon(
          onPressed: () => this.onTapCopy(context),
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
          // Make button sizing more deterministic so we can
          // size the placeholder more accurately.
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

/// Toggle button to switch between Lightning invoice and offer.
class LightningTypeToggle extends StatelessWidget {
  const LightningTypeToggle({
    super.key,
    required this.selected,
    required this.onChanged,
  });

  final PaymentOfferKind selected;
  final ValueChanged<PaymentOfferKind> onChanged;

  @override
  Widget build(BuildContext context) {
    final isInvoice = this.selected == PaymentOfferKind.lightningInvoice;

    return Container(
      decoration: BoxDecoration(
        color: LxColors.grey850,
        borderRadius: BorderRadius.circular(LxRadius.r300),
      ),
      clipBehavior: Clip.antiAlias,
      child: Row(
        children: [
          Expanded(
            child: LightningToggleButton(
              label: "Single use",
              isSelected: isInvoice,
              onTap: () => this.onChanged(PaymentOfferKind.lightningInvoice),
            ),
          ),
          Expanded(
            child: LightningToggleButton(
              label: "Reusable",
              isSelected: !isInvoice,
              onTap: () => this.onChanged(PaymentOfferKind.lightningOffer),
            ),
          ),
        ],
      ),
    );
  }
}

class LightningToggleButton extends StatelessWidget {
  const LightningToggleButton({
    super.key,
    required this.label,
    required this.isSelected,
    required this.onTap,
  });

  final String label;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final borderRadius = BorderRadius.circular(LxRadius.r300);

    return Material(
      color: this.isSelected ? LxColors.grey1000 : Colors.transparent,
      borderRadius: borderRadius,
      child: InkWell(
        onTap: this.onTap,
        borderRadius: borderRadius,
        splashColor: LxColors.grey925,
        child: Padding(
          padding: const EdgeInsets.symmetric(
            vertical: Space.s200,
            horizontal: Space.s300,
          ),
          child: Text(
            this.label,
            textAlign: TextAlign.center,
            style: TextStyle(
              fontSize: Fonts.size200,
              fontVariations: [
                this.isSelected ? Fonts.weightMedium : Fonts.weightNormal,
              ],
              color: this.isSelected ? LxColors.foreground : LxColors.grey550,
            ),
          ),
        ),
      ),
    );
  }
}

// const bottomSheetBodyPadding = Space.s600;
//
// class ReceiveSettingsBottomSheet extends StatelessWidget {
//   const ReceiveSettingsBottomSheet({super.key, required this.kind});
//
//   final PaymentOfferKind kind;
//
//   void onKindSelected(BuildContext context, PaymentOfferKind flowResult) {
//     info("ReceiveSettingsBottomSheet: selected kind: $flowResult");
//     unawaited(Navigator.of(context).maybePop(flowResult));
//   }
//
//   @override
//   Widget build(BuildContext context) {
//     return Theme(
//       data: LxTheme.light(),
//       child: Column(
//         mainAxisSize: MainAxisSize.min,
//         crossAxisAlignment: CrossAxisAlignment.start,
//         children: [
//           const SheetDragHandle(),
//           const SizedBox(height: Space.s200),
//           const Padding(
//             padding: EdgeInsets.symmetric(
//                 horizontal: bottomSheetBodyPadding, vertical: Space.s300),
//             child: HeadingText(text: "Receive settings"),
//           ),
//
//           // Lightning
//           if (this.kind.isLightning())
//             PaymentOfferKindRadio(
//               kind: PaymentOfferKind.lightningInvoice,
//               selected: this.kind,
//               title: const Text("Lightning invoice"),
//               subtitle: const Text(
//                   "Widely supported. Invoices can only be paid once!"),
//               onChanged: (kind) => this.onKindSelected(context, kind),
//             ),
//           if (this.kind.isLightning())
//             PaymentOfferKindRadio(
//               kind: PaymentOfferKind.lightningOffer,
//               selected: this.kind,
//               title: const Text("Lightning offer"),
//               subtitle: const Text(
//                   "New. Offers can be paid many times. Paste one on your twitter!"),
//               // TODO_(phlip9): uncomment when BOLT12 offers are supported.
//               // onChanged: (kind) => this.onKindSelected(context, kind),
//               onChanged: null,
//             ),
//
//           // BTC
//           if (!this.kind.isLightning())
//             PaymentOfferKindRadio(
//               kind: PaymentOfferKind.btcAddress,
//               selected: this.kind,
//               title: const Text("Bitcoin SegWit address"),
//               subtitle: const Text("Recommended. Supported by most wallets."),
//               onChanged: (kind) => this.onKindSelected(context, kind),
//             ),
//           if (!this.kind.isLightning())
//             PaymentOfferKindRadio(
//               kind: PaymentOfferKind.btcTaproot,
//               selected: this.kind,
//               title: const Text("Bitcoin Taproot address"),
//               subtitle: const Text(
//                   "Newer format. Reduced fees and increased privacy."),
//               // TODO_(phlip9): uncomment when taproot addresses are supported.
//               // onChanged: (kind) => this.onKindSelected(context, kind),
//               onChanged: null,
//             ),
//           const SizedBox(height: Space.s600),
//         ],
//       ),
//     );
//   }
// }
//
// class PaymentOfferKindRadio extends StatelessWidget {
//   const PaymentOfferKindRadio({
//     super.key,
//     required this.kind,
//     required this.selected,
//     required this.title,
//     required this.subtitle,
//     required this.onChanged,
//   });
//
//   final PaymentOfferKind kind;
//   final PaymentOfferKind selected;
//
//   final Widget title;
//   final Widget subtitle;
//
//   final void Function(PaymentOfferKind)? onChanged;
//
//   @override
//   Widget build(BuildContext context) {
//     final onChanged = this.onChanged;
//
//     return RadioListTile<PaymentOfferKind>(
//       toggleable: false,
//       controlAffinity: ListTileControlAffinity.trailing,
//       contentPadding:
//           const EdgeInsets.symmetric(horizontal: bottomSheetBodyPadding),
//       value: this.kind,
//       groupValue: this.selected,
//       onChanged: (onChanged != null) ? (kind) => onChanged(kind!) : null,
//       title: this.title,
//       subtitle: this.subtitle,
//     );
//   }
// }

class ReceiveInvoicePaymentEditPage extends StatelessWidget {
  const ReceiveInvoicePaymentEditPage({
    super.key,
    required this.prev,
    required this.fiatRate,
    required this.fiatRates,
  });
  final AmountDescription prev;
  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;

  @override
  Widget build(BuildContext context) {
    return ReceivePaymentEditPage(
      prev: this.prev,
      fiatRate: this.fiatRate,
      fiatRates: this.fiatRates,
      title: "Set amount and description",
      subtitle: "Both amount and description are optional",
      descriptionHelper: "Description (visible to sender)",
      descriptionHint: "Optional description...",
    );
  }
}

class ReceiveOfferPaymentEditPage extends StatelessWidget {
  ReceiveOfferPaymentEditPage({super.key, required this.prev})
    : clearedPrev = AmountDescription(
        amountSats: prev.amountSats,
        description: prev.description?.startsWith("Pay to ₿") == true
            ? null
            : prev.description,
      );
  final AmountDescription prev;

  // People edit the offer to change the default, so we pre-clear the
  // description if it looks like the default
  final AmountDescription clearedPrev;

  @override
  Widget build(BuildContext context) {
    return ReceivePaymentEditPage(
      prev: this.clearedPrev,
      title: "Set amount and description",
      subtitle: "Sender can pay more than this amount",
      descriptionHelper: "Description (visible to sender)",
      descriptionHint: "Optional description...",
    );
  }
}

/// A page for the user to set an optional amount and/or optional description on
/// their inbound payment details.
class ReceivePaymentEditPage extends StatefulWidget {
  const ReceivePaymentEditPage({
    super.key,
    required this.prev,
    this.fiatRate,
    this.fiatRates,
    required this.title,
    required this.subtitle,
    required this.descriptionHelper,
    required this.descriptionHint,
  });

  final AmountDescription prev;

  /// The fiat rate the amount is converted with, or `null` for BTC only.
  final ValueListenable<FiatRate?>? fiatRate;

  /// Rates for switching the amount's unit, or `null` to disable switching.
  final ValueListenable<FiatRates?>? fiatRates;
  final String title;
  final String subtitle;
  final String descriptionHelper;
  final String descriptionHint;

  @override
  State<ReceivePaymentEditPage> createState() => _ReceivePaymentEditPageState();
}

class _ReceivePaymentEditPageState extends State<ReceivePaymentEditPage> {
  final GlobalKey<PaymentAmountInputState> amountKey = GlobalKey();

  /// The fiat rate when this page was shown.
  late final FiatRate? frozenFiatRate = this.widget.fiatRate?.value;

  /// All fiat rates when this page was shown.
  late final FiatRates? frozenFiatRates = this.widget.fiatRates?.value;

  final GlobalKey<FormFieldState<String>> descriptionFieldKey = GlobalKey();

  void onConfirm() {
    final amountInput = this.amountKey.currentState!;
    if (!amountInput.validate()) return;

    // Treat an empty or sub-sat amount as "no amount", since this flow's output
    // is denominated in whole sats.
    final amountMsat = amountInput.msat.value;
    final int? amountSats = (amountMsat != null && amountMsat >= 1000)
        ? amountMsat ~/ 1000
        : null;

    final descriptionState = this.descriptionFieldKey.currentState!;
    if (!descriptionState.validate()) return;
    final description = descriptionState.value?.nonEmpty();

    final flowResult = AmountDescription(
      amountSats: amountSats,
      description: description,
    );
    unawaited(Navigator.of(this.context).maybePop(flowResult));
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
          HeadingText(text: this.widget.title),
          SubheadingText(text: this.widget.subtitle),
          const SizedBox(height: Space.s700),

          // <amount> sats
          PaymentAmountInput(
            key: this.amountKey,
            initialFiatCurrency: this.frozenFiatRate?.fiat,
            fiatRates: this.frozenFiatRates,
            allowEmpty: true,
            allowZero: true,
            initialMsatValue: switch (this.widget.prev.amountSats) {
              null => null,
              final sats => sats * 1000,
            },
          ),

          const SizedBox(height: Space.s500),

          Padding(
            padding: const EdgeInsets.only(bottom: 6.0),
            child: Text(
              this.widget.descriptionHelper,
              style: Fonts.fontUI.copyWith(
                color: LxColors.grey600,
                fontSize: Fonts.size100,
              ),
            ),
          ),

          PaymentNoteInput(
            fieldKey: this.descriptionFieldKey,
            onSubmit: this.onConfirm,
            initialNote: this.widget.prev.description,
            hintText: this.widget.descriptionHint,
          ),

          const SizedBox(height: Space.s400),
        ],
        bottom: LxFilledButton(
          label: const Text("Confirm"),
          icon: const Icon(LxIcons.next),
          onTap: this.onConfirm,
        ),
      ),
    );
  }
}
