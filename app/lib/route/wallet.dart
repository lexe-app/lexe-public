// The primary wallet page.

import 'dart:async' show StreamSubscription, TimeoutException, unawaited;
import 'dart:math' as math;

import 'package:app_rs_dart/ffi/api.dart'
    show FiatRate, GetHumanBitcoinAddressResponse, NodeInfo;
import 'package:app_rs_dart/ffi/app.dart' show AppHandle;
import 'package:app_rs_dart/ffi/settings.dart'
    show Settings, WalletFundingState;
import 'package:app_rs_dart/ffi/types.dart'
    show
        BestPaymentUriMethods,
        ClaimMethod,
        ClientPaymentId,
        Config,
        Payment,
        PaymentCreatedIndex,
        PaymentDirection,
        PaymentKind_AutoWithdrawOnchain,
        PaymentKind_BuyCashApp,
        PaymentKind_ExclusiveAddress,
        PaymentKind_HumanBitcoinAddress,
        PaymentKind_Invoice,
        PaymentKind_LightningAddress,
        PaymentKind_Offer,
        PaymentKind_Onchain,
        PaymentKind_PartnerFeePayout,
        PaymentKind_Spontaneous,
        PaymentKind_Unknown,
        PaymentKind_WaivedChannelFee,
        PaymentKind_WaivedLiquidityFee,
        PaymentMethod,
        PaymentRail,
        PaymentRail_Invoice,
        PaymentRail_Offer,
        PaymentRail_Onchain,
        PaymentRail_Spontaneous,
        PaymentRail_Unknown,
        PaymentRail_WaivedFee,
        PaymentStatus,
        ShortPayment,
        hbaClaimMinBalanceSats;
import 'package:app_rs_dart/ffi/types.ext.dart'
    show PaymentRailExt, ShortPaymentExt;
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show TapGestureRecognizer;
import 'package:flutter/material.dart';
import 'package:intl/intl.dart' show NumberFormat;
import 'package:lexeapp/app_data.dart' show LxAppData;
import 'package:lexeapp/cfg.dart' show UserAgent, lexeDocsUrl;
import 'package:lexeapp/clipboard.dart' show LxClipboard;
import 'package:lexeapp/components.dart'
    show
        BackgroundErrorButton,
        FilledTextPlaceholder,
        HeadingText,
        ListIcon,
        LxFilledButton,
        LxRefreshButton,
        MultiTapDetector,
        MultistepFlow,
        ScrollableSinglePageBody,
        SliverPullToRefresh,
        SplitAmountText,
        SubBalanceRow,
        showModalAsyncFlow;
import 'package:lexeapp/currency_format.dart' as currency_format;
import 'package:lexeapp/date_format.dart' as date_format;
import 'package:lexeapp/feature_flags.dart' show FeatureFlags;
import 'package:lexeapp/gdrive_auth.dart';
import 'package:lexeapp/notifier_ext.dart';
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/buy.dart' show BuyPage;
import 'package:lexeapp/route/channels.dart' show ChannelsPage;
import 'package:lexeapp/route/claim/page.dart';
import 'package:lexeapp/route/claim/state.dart' show ClaimFlowResult;
import 'package:lexeapp/route/clients.dart';
import 'package:lexeapp/route/debug.dart' show DebugPage;
import 'package:lexeapp/route/initial_deposit/page.dart'
    show InitialDepositPage;
import 'package:lexeapp/route/lexe_connect.dart' show LexeConnectFlowResult;
import 'package:lexeapp/route/node_info.dart' show NodeInfoPage;
import 'package:lexeapp/route/open_channel.dart' show OpenChannelPage;
import 'package:lexeapp/route/payment_detail.dart'
    show PaymentDetailPage, PaymentSource, cancelPaymentFlow;
import 'package:lexeapp/route/profile.dart'
    show EditHumanBitcoinAddressPage, minHbaClaimBalanceMessage;
import 'package:lexeapp/route/receive/page.dart' show ReceivePaymentPage;
import 'package:lexeapp/route/scan.dart' show ScanPage;
import 'package:lexeapp/route/security.dart';
import 'package:lexeapp/route/send/page.dart' show SendPaymentPage;
import 'package:lexeapp/route/send/state.dart' show SendFlowResult, SendState;
import 'package:lexeapp/route/settings.dart' show SettingsPage;
import 'package:lexeapp/route/uri/page.dart'
    show NeedUriPage, SendOrClaimChoiceSheet, UriChoice, pushAuthFlow;
import 'package:lexeapp/route/uri/state.dart'
    show
        NeedUriState,
        UriFlowResult,
        UriFlowResult_Claim,
        UriFlowResult_LexeConnect,
        UriFlowResult_LnurlAuth,
        UriFlowResult_Send;
import 'package:lexeapp/service/background_error.dart'
    show BackgroundError, BackgroundErrorKind, BackgroundErrorService;
import 'package:lexeapp/service/fiat_rates.dart' show FiatRateService;
import 'package:lexeapp/service/human_bitcoin_address.dart'
    show GetHumanBitcoinAddressResponseExt, HumanBitcoinAddressService;
import 'package:lexeapp/service/node_info.dart' show NodeInfoService;
import 'package:lexeapp/service/payment_sync.dart' show PaymentSyncService;
import 'package:lexeapp/service/provision.dart' show ProvisionService;
import 'package:lexeapp/service/refresh.dart' show RefreshService;
import 'package:lexeapp/service/root_seed_store.dart'
    show SecretStoreRootSeedStore;
import 'package:lexeapp/service/user_settings.dart' show UserSettingsService;
import 'package:lexeapp/settings.dart' show LxSettings;
import 'package:lexeapp/share.dart' show LxShare;
import 'package:lexeapp/style.dart'
    show Fonts, LxColors, LxIcons, LxRadius, Space;
import 'package:lexeapp/types.dart' show BalanceKind, BalanceState;
import 'package:lexeapp/uri_events.dart' show UriEvents;
import 'package:lexeapp/url.dart' as url;

class WalletPage extends StatefulWidget {
  const WalletPage({
    super.key,
    required this.config,
    required this.app,
    required this.settings,
    required this.appData,
    required this.featureFlags,
    required this.uriEvents,
    required this.gdriveAuth,
  });

  final Config config;
  final AppHandle app;
  final LxSettings settings;
  final LxAppData appData;
  final FeatureFlags featureFlags;
  final UriEvents uriEvents;
  final GDriveAuth gdriveAuth;

  @override
  WalletPageState createState() => WalletPageState();
}

class WalletPageState extends State<WalletPage> {
  final GlobalKey<ScaffoldState> scaffoldKey = GlobalKey();

  /// Manages page refresh state.
  final RefreshService refreshService = RefreshService();

  late final BackgroundErrorService errorService = BackgroundErrorService();

  /// Maintains the fiat exchange rate feed, combined with the user's preferred
  /// fiat as a [Stream<FiatRate>].
  late final FiatRateService fiatRateService;

  /// Sync payments on refresh.
  late final PaymentSyncService paymentSyncService = PaymentSyncService(
    app: this.widget.app,
    onError: (err) =>
        this.errorService.enqueue(BackgroundError.paymentSync(err)),
  );
  late final LxListener paymentSyncOnRefresh;

  /// Fetch [NodeInfo] on refresh.
  late final NodeInfoService nodeInfoService = NodeInfoService(
    app: this.widget.app,
  );
  late final LxListener nodeInfoFetchOnRefresh;

  /// Fetch the node-authoritative user settings once, after provisioning.
  late final UserSettingsService userSettingsService = UserSettingsService(
    app: this.widget.app,
    appData: this.widget.appData,
  );

  /// Provision node.
  late final ProvisionService provisionService = ProvisionService(
    app: this.widget.app,
  );
  late final LxListener provisionOnRefresh;

  /// Fetch human Bitcoin address.
  late final HumanBitcoinAddressService humanBitcoinAddressService =
      HumanBitcoinAddressService(
        app: this.widget.app,
        appData: this.widget.appData,
      );

  /// Compute [BalanceState] from [FiatRate] and [NodeInfo] signals.
  late final ComputedValueListenable<BalanceState> balanceState;

  /// When to show refresh loading indicator.
  late final ComputedValueListenable<bool> isRefreshing;

  /// The wallet page listens to URI events. We'll navigate to the right page
  /// after a user scans/taps a bitcoin/lightning URI.
  late StreamSubscription<String> uriEventsListener;

  @override
  void dispose() {
    // Dispose in reverse field order.
    this.uriEventsListener.cancel();
    this.isRefreshing.dispose();
    this.balanceState.dispose();
    this.provisionOnRefresh.dispose();
    this.provisionService.dispose();
    this.humanBitcoinAddressService.dispose();
    this.nodeInfoFetchOnRefresh.dispose();
    this.nodeInfoService.dispose();
    this.userSettingsService.dispose();
    this.paymentSyncOnRefresh.dispose();
    this.paymentSyncService.dispose();
    this.fiatRateService.dispose();
    this.errorService.dispose();
    this.refreshService.dispose();

    super.dispose();
  }

  @override
  void initState() {
    super.initState();

    /// We start listening for errors in the background.
    this.errorService.init();

    // Start fetching fiat rates in the background. We fetch the fiat rates on a
    // separate timer from the syncPayments and nodeInfo fetchers, since they
    // update on a different cadence (exactly 15 min vs unknowable) and from a
    // different source (lexe backend vs user node).
    this.fiatRateService = FiatRateService.start(
      app: this.widget.app,
      appData: this.widget.appData,
      onError: (err) =>
          this.errorService.enqueue(BackgroundError.fiatRates(err)),
    );

    // Provision node on refresh.
    this.provisionOnRefresh = this.refreshService.refresh.listen(
      () => this.provisionService.provision(),
    );

    // Sync payments on refresh.
    this.paymentSyncOnRefresh = this.refreshService.refresh.listen(
      () => this.provisionService.wrapListener(this.paymentSyncService.sync),
    );

    // Fetch [NodeInfo] on refresh.
    this.nodeInfoFetchOnRefresh = this.refreshService.refresh.listen(
      () => this.provisionService.wrapListener(this.nodeInfoService.fetch),
    );

    // A stream of `BalanceState`s that gets updated when `nodeInfos` or
    // `fiatRate` are updated.
    this.balanceState = combine2(
      this.nodeInfoService.nodeInfo,
      this.fiatRateService.fiatRate,
      (nodeInfo, fiatRate) {
        final balance = BalanceState(
          balanceSats: nodeInfo?.balance,
          fiatRate: fiatRate,
        );
        info("balance-state: $balance");
        return balance;
      },
    );

    // When the refresh button should show a loading spinner.
    this.isRefreshing = combine3(
      this.provisionService.isProvisioning,
      this.paymentSyncService.isSyncing,
      this.nodeInfoService.isFetching,
      (isProvisioning, isSyncing, isFetching) =>
          isProvisioning || isSyncing || isFetching,
    );

    // Listen to platform URI events (e.g., user taps a "lightning:" URI in
    // their browser).
    this.uriEventsListener = this.widget.uriEvents.uriStream.listen(
      this.onUriEvent,
    );

    // On provision we trigger a refresh.
    this.provisionService.isProvisioned.addListener(() {
      if (this.provisionService.isProvisioned.value) {
        this.refreshService.triggerRefreshUnthrottled();
        // Tries to fetch and update the cached HBA from the node.
        unawaited(this.humanBitcoinAddressService.fetch());
        // Likewise for the cached user settings.
        unawaited(this.userSettingsService.fetch());
      }
    });

    // Try to provision the node.
    unawaited(this.provisionService.provision());
  }

  /// User triggers a refresh (fetch balance, fiat rates, payment sync).
  /// NOTE: the refresh stream is throttled to max every 3 sec.
  void triggerRefresh() => this.refreshService.triggerRefresh();

  /// Start a new burst refresh.
  void triggerBurstRefresh() => this.refreshService.triggerBurstRefresh();

  /// Handle a payment method result; null on error or cancel
  Future<UriFlowResult?> _handlePaymentMethod(
    NeedUriState uriFlowCtx,
    PaymentMethod paymentMethod,
  ) async {
    // Enter send flow; try immediately preflighting, showing a spinner
    // during the wait and an error modal if something goes wrong.
    // TODO(nicole): 2x showModalAsyncFlow causes a flicker effect; need to fix
    final result = await showModalAsyncFlow(
      context: this.context,
      future: uriFlowCtx.enterSendFlow(paymentMethod),
      // TODO(phlip9): error messages need work
      errorBuilder: (context, err) => AlertDialog(
        title: const Text("Issue with preflighting payment"),
        content: Text(err),
        scrollable: true,
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text("Close"),
          ),
        ],
      ),
    );
    info("WalletPage: uriEvent: preflight result: $result");
    if (!this.mounted || result == null) return null;

    final SendState sendCtx;
    switch (result) {
      case Ok(:final ok):
        sendCtx = ok;
      case Err(:final err):
        error("WalletPage: Failed to preflight payment: $err");
        return null;
    }

    // If the user successfully sent a payment, we'll get the new payment's
    // `PaymentCreatedIndex` from the flow. O/w canceling the flow will give us `null`.
    final SendFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) =>
            SendPaymentPage(sendCtx: sendCtx, startNewFlow: true),
      ),
    );

    info("WalletPage: uriEvent: send-flowResult: $flowResult");

    // User canceled
    if (!this.mounted || flowResult == null) return null;

    return UriFlowResult_Send(flowResult);
  }

  /// Handle a claim method result; null on error or cancel
  Future<UriFlowResult?> _handleClaimMethod(
    NeedUriState uriFlowCtx,
    ClaimMethod claimMethod,
  ) async {
    // Enter claim flow
    final claimCtx = uriFlowCtx.enterClaimFlow(claimMethod);

    // Navigate to the appropriate claim page and get the flow result
    final ClaimFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) =>
            ClaimPaymentPage(claimCtx: claimCtx, startNewFlow: true),
      ),
    );
    info("WalletPage: uriEvent: claim-flowResult: $flowResult");
    if (!this.mounted || flowResult == null) return null;

    return UriFlowResult_Claim(flowResult);
  }

  /// When a user taps a payment URI (ex: "lightning:") in another app/browser,
  /// and chooses Lexe to handle it, we'll try to open a new send flow to handle
  /// it.
  Future<void> onUriEvent(String uri) async {
    // TODO(phlip9): one issue here is: what to do if we get _another_ payment
    // URI while we're already mid send flow? Probably the right thing to do is
    // ask the user if they want to interrupt their current flow, and then
    // replace the current flow with a new flow if they agree.

    // For now, just queue up events while we're already handling one.
    this.uriEventsListener.pause();

    try {
      info("WalletPage: uriEvent: $uri");

      // Wait for NodeInfo to be available (if not already)
      final uriFlowCtxResult = await this.collectUriFlowContext();

      // Canceled or timeout
      if (!this.mounted || uriFlowCtxResult.isErr) return;
      final uriFlowCtx = uriFlowCtxResult.unwrap();

      // Resolve the URI to a payment/claim/auth method, with a spinner
      // TODO(nicole): 2x showModalAsyncFlow causes a flicker effect; need to fix
      final resolveResult = await showModalAsyncFlow(
        context: this.context,
        future: uriFlowCtx.resolve(uri),
        errorBuilder: (context, err) => AlertDialog(
          title: const Text("Issue with resolving URI"),
          content: Text(err),
          scrollable: true,
          actions: [
            TextButton(
              onPressed: () => Navigator.of(context).pop(),
              child: const Text("Close"),
            ),
          ],
        ),
      );
      // User canceled
      if (!this.mounted || resolveResult == null) return;

      final BestPaymentUriMethods best;
      switch (resolveResult) {
        case Ok(:final ok):
          best = ok;
        case Err(:final err):
          error("WalletPage: Failed to resolve URI: $err");
          return;
      }

      // Branch accordingly, entering the send, claim, or auth flow
      final UriFlowResult? flowResult;
      switch ((best.paymentMethod, best.claimMethod, best.authMethod)) {
        case (final paymentMethod?, final claimMethod?, _):
          final UriChoice? userChoice = await SendOrClaimChoiceSheet.show(
            context: this.context,
            paymentMethod: paymentMethod,
            claimMethod: claimMethod,
          );
          if (userChoice == null) return;
          flowResult = switch (userChoice) {
            UriChoice.send => await this._handlePaymentMethod(
              uriFlowCtx,
              paymentMethod,
            ),
            UriChoice.claim => await this._handleClaimMethod(
              uriFlowCtx,
              claimMethod,
            ),
          };
        case (final paymentMethod?, _, _):
          flowResult = await this._handlePaymentMethod(
            uriFlowCtx,
            paymentMethod,
          );
        case (_, final claimMethod?, _):
          flowResult = await this._handleClaimMethod(uriFlowCtx, claimMethod);
        case (_, _, final authMethod?):
          flowResult = await pushAuthFlow(
            this.context,
            this.widget.app,
            authMethod,
          );
        case _:
          error(
            "WalletPage: unreachable: Resolve didn't return a payment, claim, "
            "or auth method for URI",
          );
          return;
      }

      // Canceled or errored
      if (!this.mounted || flowResult == null) return;

      // Refresh and open new payment detail
      await this.onUriFlowSuccess(flowResult);
    } finally {
      this.uriEventsListener.resume();
    }
  }

  /// Open the left drawer.
  void openScaffoldDrawer() {
    this.scaffoldKey.currentState?.openDrawer();
  }

  /// Open the [ChannelsPage] for the user to manage their lightning channels.
  Future<void> onOpenChannelsPage() async {
    // We want to reuse the same cached [NodeInfo] while allowing the
    // [ChannelsPage] to fetch on its own cadence, so we'll pass down the
    // [NodeInfoService] but pause the refresher on this page.
    this.refreshService.pauseBackgroundRefresh();

    try {
      await Navigator.of(this.context).push(
        MaterialPageRoute(
          builder: (context) => ChannelsPage(
            app: this.widget.app,
            fiatRate: this.fiatRateService.fiatRate,
            fiatRates: this.fiatRateService.fiatRates,
            balanceState: this.balanceState,
            nodeInfoService: this.nodeInfoService,
          ),
        ),
      );
    } finally {
      if (this.mounted) this.refreshService.resumeBackgroundRefresh();
    }
  }

  /// Open the [OpenChannelPage] directly for the user to open a channel.
  Future<void> onOpenChannelPage() async {
    this.refreshService.pauseBackgroundRefresh();

    try {
      await Navigator.of(this.context).push(
        MaterialPageRoute(
          builder: (context) => OpenChannelPage(
            app: this.widget.app,
            balanceState: this.balanceState,
            fiatRates: this.fiatRateService.fiatRates,
          ),
        ),
      );
    } finally {
      if (this.mounted) this.refreshService.resumeBackgroundRefresh();
    }
  }

  /// Called when the "Receive" button is pressed. Pushes the receive payment
  /// page onto the navigation stack.
  Future<void> onReceivePressed() async {
    final uriFlowCtx = this.tryCollectUriFlowContext();
    if (uriFlowCtx == null) return;

    // Navigate to receive page and wait for user to return to wallet screen.
    // Since the NeedUriPage can be accessed from here, the flow might return
    // a flowResult.
    final UriFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => MultistepFlow<UriFlowResult>(
          builder: (context) => ReceivePaymentPage(
            app: this.widget.app,
            appData: this.widget.appData,
            featureFlags: this.widget.featureFlags,
            provisionService: this.provisionService,
            fiatRate: this.fiatRateService.fiatRate,
            fiatRates: this.fiatRateService.fiatRates,
            settings: this.widget.settings,
            uriFlowCtx: uriFlowCtx,
          ),
        ),
      ),
    );
    if (!this.mounted) return;

    // Maybe user received a payment, burst refresh to pick it up if we're lucky.
    // TODO(phlip9): real event stream from node should make this unnecessary.
    if (flowResult == null) return this.triggerBurstRefresh();

    // If we got a flow result, that means the user completed a need-URI flow
    await this.onUriFlowSuccess(flowResult);
  }

  /// Called when the "Fund your wallet" banner is tapped (NonFunded state).
  Future<void> onInitialDepositBannerTap() async {
    await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => InitialDepositPage(
          fiatRate: this.fiatRateService.fiatRate,
          fiatRates: this.fiatRateService.fiatRates,
        ),
      ),
    );
    if (!this.mounted) return;

    // Maybe user received a payment, burst refresh to pick it up.
    this.triggerBurstRefresh();
  }

  /// Called when the "Add more funds" banner is tapped (ChannelReserveNotMet).
  /// Skips method selection and goes directly to Lightning amount page.
  Future<void> onLightningOnlyDepositBannerTap() async {
    await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => InitialDepositPage(
          lightningOnly: true,
          fiatRate: this.fiatRateService.fiatRate,
          fiatRates: this.fiatRateService.fiatRates,
        ),
      ),
    );
    if (!this.mounted) return;

    // Maybe user received a payment, burst refresh to pick it up.
    this.triggerBurstRefresh();
  }

  /// Called when the "Send" button is pressed. Pushes the URI collection page
  /// onto the navigation stack.
  Future<void> onSendPressed() async {
    final uriFlowCtx = this.tryCollectUriFlowContext();
    if (uriFlowCtx == null) return;

    // If the user successfully sent a payment, we'll get the new payment's
    // `PaymentCreatedIndex` from the flow. O/w canceling the flow will give us `null`.
    final UriFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => NeedUriPage(
          uriFlowCtx: uriFlowCtx,
          startNewFlow: true,
          expectClaimFlow: false,
        ),
      ),
    );

    info("WalletPage: onSendPressed: flowResult: $flowResult");

    // User canceled
    if (!this.mounted || flowResult == null) return;

    // Refresh and open new payment detail
    await this.onUriFlowSuccess(flowResult);
  }

  /// Called when the "Buy" button is pressed. Pushes the [BuyPage] which
  /// prompts for an amount, mints a Lightning invoice, and opens a Cash App
  /// deep link to pay it.
  Future<void> onBuyPressed() async {
    await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => BuyPage(
          app: this.widget.app,
          fiatRate: this.fiatRateService.fiatRate,
          fiatRates: this.fiatRateService.fiatRates,
        ),
      ),
    );
    if (!this.mounted) return;

    // Maybe the user completed the buy via Cash App; burst refresh to pick it up.
    this.triggerBurstRefresh();
  }

  /// Called when the "Scan" button is pressed. Pushes the QR scan page onto the
  /// navigation stack.
  Future<void> onScanPressed() async {
    final uriFlowCtx = this.tryCollectUriFlowContext();
    if (uriFlowCtx == null) return;

    // If the user successfully sent a payment, we'll get the new payment's
    // `PaymentCreatedIndex` from the flow. O/w canceling the flow will give us `null`.
    //
    // Note: this is inside a MultistepFlow so "back" goes back a step while
    // "close" exits the flow to this page again.
    final UriFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_context) => MultistepFlow<UriFlowResult>(
          builder: (_context) => ScanPage(uriFlowCtx: uriFlowCtx),
        ),
      ),
    );
    info("WalletPage: onScanPressed: flowResult: $flowResult");

    // User canceled
    if (!this.mounted || flowResult == null) return;

    // Refresh and open new payment detail
    await this.onUriFlowSuccess(flowResult);
  }

  /// Collect up all the relevant context needed to support a new send payment
  /// flow, and wait until it's available if it's not already immediately
  /// available.
  Future<Result<NeedUriState, TimeoutException>> collectUriFlowContext() async {
    final nodeInfo = this.nodeInfoService.nodeInfo.value;
    if (nodeInfo != null) return Ok(this.nodeInfoIntoSendContext(nodeInfo));

    final res = await Result.tryAsync<NodeInfo, TimeoutException>(
      () => this.nodeInfoService.nodeInfo
          .nextValue()
          .then((nodeInfo) => nodeInfo!)
          .timeout(const Duration(seconds: 15)),
    );
    return res.map(this.nodeInfoIntoSendContext);
  }

  /// Collect up all the relevant context needed to support a new send payment
  /// flow.
  NeedUriState? tryCollectUriFlowContext() {
    final nodeInfo = this.nodeInfoService.nodeInfo.value;
    // Ignore Send/Scan button press, we haven't fetched the node info yet.
    if (nodeInfo == null) return null;
    return this.nodeInfoIntoSendContext(nodeInfo);
  }

  NeedUriState nodeInfoIntoSendContext(NodeInfo nodeInfo) => NeedUriState(
    app: this.widget.app,
    configNetwork: this.widget.config.network,
    balance: nodeInfo.balance,
    clientPaymentId: ClientPaymentId.generate(),
    fiatRate: this.fiatRateService.fiatRate,
    fiatRates: this.fiatRateService.fiatRates,
  );

  /// Called after the user has successfully sent a new payment and the send
  /// flow has popped back to the wallet page. We'll trigger a refresh, wait
  /// for the next payments sync, then open the payment detail page for the
  /// new page.
  ///
  /// For lightning payments, we'll also start burst refreshing, so we can
  /// quickly pick up any status changes.
  ///
  /// An approved LexeConnect request instead opens the client credentials
  /// page, which lists the new credential.
  Future<void> onUriFlowSuccess(UriFlowResult flowResult) async {
    final Payment payment;
    switch (flowResult) {
      case UriFlowResult_Send(:final sendFlowResult):
        payment = sendFlowResult.payment;
      case UriFlowResult_Claim(:final claimFlowResult):
        payment = claimFlowResult.payment;
      case UriFlowResult_LexeConnect(:final lexeConnectFlowResult):
        if (lexeConnectFlowResult == LexeConnectFlowResult.approved) {
          this.onClientsMenuPressed();
        }
        return;
      case UriFlowResult_LnurlAuth():
        return;
    }

    // Lightning payments actually have a chance to finalize in the next few
    // seconds, so start a burst refresh.
    switch (payment.kind.rail()) {
      case PaymentRail_Invoice() ||
          PaymentRail_Spontaneous() ||
          PaymentRail_Offer():
        this.triggerBurstRefresh();
      case PaymentRail_Onchain():
        this.triggerRefresh();
      // Waived fee payments are info entries, no special refresh needed.
      case PaymentRail_WaivedFee() || PaymentRail_Unknown():
        break;
    }

    // Open the payment detail page to this unsynced payment.
    this.onPaymentTap(payment.index, PaymentSource.unsynced(payment));
  }

  /// Called when one of the payments in the [SliverPaymentsList] is tapped.
  void onPaymentTap(
    PaymentCreatedIndex paymentCreatedIndex,
    PaymentSource paymentSource,
  ) {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => PaymentDetailPage(
          app: this.widget.app,
          settings: this.widget.settings,
          paymentCreatedIndex: paymentCreatedIndex,
          paymentSource: paymentSource,
          paymentsUpdated: this.paymentSyncService.updated,
          fiatRate: this.fiatRateService.fiatRate,
          isSyncing: this.paymentSyncService.isSyncing,
          triggerRefresh: this.triggerRefresh,
        ),
      ),
    );
  }

  /// Called when "Node info" is pressed in the menu drawer.
  void onNodeInfoMenuPressed() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => NodeInfoPage(
          nodeInfo: this.nodeInfoService.nodeInfo,
          userInfo: this.widget.app.walletUser(),
          app: this.widget.app,
        ),
      ),
    );
  }

  /// Called when "Client credentials" is pressed in the menu drawer.
  void onClientsMenuPressed() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => ClientsPage(
          app: this.widget.app,
          fiatRate: this.fiatRateService.fiatRate,
          fiatRates: this.fiatRateService.fiatRates,
          network: this.widget.config.network,
        ),
      ),
    );
  }

  /// Called when "Debug" is pressed in the menu drawer.
  void onDebugMenuPressed() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => DebugPage(
          config: this.widget.config,
          app: this.widget.app,
          appData: this.widget.appData,
          settings: this.widget.settings,
          gdriveAuth: this.widget.gdriveAuth,
        ),
      ),
    );
  }

  /// Called when "Security" is pressed in the menu drawer.
  void onSecurityMenuPressed() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => SecurityPage(
          config: this.widget.config,
          app: this.widget.app,
          gdriveAuth: this.widget.gdriveAuth,
          rootSeedStore: SecretStoreRootSeedStore(config: this.widget.config),
        ),
      ),
    );
  }

  /// Called when "Settings" is pressed in the menu drawer.
  void onSettingsMenuPressed() {
    Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => SettingsPage(
          fiatRateService: this.fiatRateService,
          userSettingsService: this.userSettingsService,
        ),
      ),
    );
  }

  /// Called when "Documentation" is pressed in the menu drawer.
  void onDocsMenuPressed() {
    unawaited(url.open(lexeDocsUrl));
  }

  /// Called when "Profile" (edit username) is pressed in the menu drawer.
  Future<void> onProfileMenuPressed() async {
    // The node rejects custom HBA claims below the minimum balance; tell the
    // user to top up instead of sending them to the edit page.
    final int? totalSats = this.balanceState.value.totalSats();
    if (totalSats != null && totalSats < hbaClaimMinBalanceSats) {
      await showDialog<void>(
        context: this.context,
        builder: (context) => AlertDialog(
          title: const Text("Insufficient balance"),
          content: Text(minHbaClaimBalanceMessage()),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(context).pop(),
              child: const Text("Close"),
            ),
          ],
        ),
      );
      return;
    }

    // Navigate to the HBA edit flow
    await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (context) => MultistepFlow<String?>(
          builder: (_) => EditHumanBitcoinAddressPage(
            humanBitcoinAddressService: this.humanBitcoinAddressService,
            balanceState: this.balanceState,
          ),
        ),
      ),
    );
  }

  bool get showNotificationTab =>
      this.provisionService.shouldDisplayWarning.value;

  Color? get appBarBackgroundColor =>
      this.showNotificationTab ? LxColors.warningBackground : null;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      key: this.scaffoldKey,
      extendBodyBehindAppBar: true,
      appBar: _WalletAppBar(
        provisionService: this.provisionService,
        onOpenDrawer: this.openScaffoldDrawer,
        isRefreshing: this.isRefreshing,
        triggerRefresh: this.triggerRefresh,
        backgroundErrorService: this.errorService,
      ),
      drawer: WalletDrawer(
        config: this.widget.config,
        humanBitcoinAddressService: this.humanBitcoinAddressService,
        onSettingsMenuPressed: this.onSettingsMenuPressed,
        onChannelsMenuPressed: this.onOpenChannelsPage,
        onNodeInfoMenuPressed: this.onNodeInfoMenuPressed,
        onClientsMenuPressed: this.onClientsMenuPressed,
        onDebugMenuPressed: this.onDebugMenuPressed,
        onSecurityMenuPressed: this.onSecurityMenuPressed,
        onDocsMenuPressed: this.onDocsMenuPressed,
        onProfileMenuPressed: this.onProfileMenuPressed,
      ),
      body: ScrollableSinglePageBody(
        padding: EdgeInsets.zero,
        bodySlivers: [
          // Pull-to-refresh
          SliverPullToRefresh(onRefresh: this.triggerRefresh),

          // The primary wallet page content
          //
          // * Balance
          // * Wallet Actions (Fund, Receive, Send, ...)
          SliverToBoxAdapter(
            child: Column(
              children: [
                const SizedBox(height: Space.s1000),
                // Primary wallet balance and sub-balances
                ValueListenableBuilder(
                  valueListenable: this.balanceState,
                  builder: (context, balanceState, child) => BalanceWidget(
                    state: balanceState,
                    settings: this.widget.settings,
                    onOpenChannelsPage: this.onOpenChannelsPage,
                  ),
                ),
                const SizedBox(height: Space.s700),

                // Primary wallet actions and/or funding state banners
                if (this.widget.featureFlags.showWalletBanners)
                  ValueListenableBuilder(
                    valueListenable: this.widget.settings.onboardingStatus,
                    builder: (context, onboardingStatus, child) {
                      final fundingState =
                          onboardingStatus?.walletFundingState ??
                          WalletFundingState.funded;
                      return switch (fundingState) {
                        // Banner only (no WalletActions)
                        WalletFundingState.nonFunded => WalletBanner.nonFunded(
                          onTap: this.onInitialDepositBannerTap,
                        ),
                        // Banner only (no WalletActions)
                        WalletFundingState.channelReserveNotMet =>
                          WalletBanner.channelReserveNotMet(
                            onTap: this.onLightningOnlyDepositBannerTap,
                          ),
                        // WalletActions + banner below
                        WalletFundingState.onChainDeposited => Column(
                          children: [
                            WalletActions(
                              onScanPressed: this.onScanPressed,
                              onReceivePressed: this.onReceivePressed,
                              onSendPressed: this.onSendPressed,
                              onBuyPressed: this.onBuyPressed,
                            ),
                            const SizedBox(height: Space.s500),
                            WalletBanner.onChainDeposited(
                              onTap: this.onOpenChannelPage,
                            ),
                          ],
                        ),
                        // WalletActions + banner below
                        WalletFundingState.channelOpening => Column(
                          children: [
                            WalletActions(
                              onScanPressed: this.onScanPressed,
                              onReceivePressed: this.onReceivePressed,
                              onSendPressed: this.onSendPressed,
                              onBuyPressed: this.onBuyPressed,
                            ),
                            const SizedBox(height: Space.s500),
                            WalletBanner.channelOpening(
                              onTap: this.onOpenChannelsPage,
                            ),
                          ],
                        ),
                        // WalletActions only (no banner)
                        WalletFundingState.funded => WalletActions(
                          onScanPressed: this.onScanPressed,
                          onReceivePressed: this.onReceivePressed,
                          onSendPressed: this.onSendPressed,
                          onBuyPressed: this.onBuyPressed,
                        ),
                      };
                    },
                  )
                else
                  Column(
                    children: [
                      // Primary wallet actions
                      WalletActions(
                        onScanPressed: this.onScanPressed,
                        onReceivePressed: this.onReceivePressed,
                        onSendPressed: this.onSendPressed,
                        onBuyPressed: this.onBuyPressed,
                      ),

                      // Situational hints and prompts
                      ValueListenableBuilder(
                        valueListenable: this.balanceState,
                        builder: (_context, balanceState, _child) =>
                            WalletHints(
                              balanceState: balanceState,
                              onOpenChannelPage: this.onOpenChannelPage,
                            ),
                      ),
                    ],
                  ),
                const SizedBox(height: Space.s600),
              ],
            ),
          ),

          // Pending payments && not junk + header
          ListenableBuilder(
            listenable: this.paymentSyncService.updated,
            builder: (context, child) => SliverPaymentsList(
              app: this.widget.app,
              settings: this.widget.settings,
              filter: PaymentsListFilter.pendingNotJunk,
              onPaymentTap: this.onPaymentTap,
              triggerRefresh: this.triggerRefresh,
            ),
          ),

          // Completed+Failed && not junk payments + header
          ListenableBuilder(
            listenable: this.paymentSyncService.updated,
            builder: (context, child) => SliverPaymentsList(
              app: this.widget.app,
              settings: this.widget.settings,
              filter: PaymentsListFilter.finalizedNotJunk,
              onPaymentTap: this.onPaymentTap,
              triggerRefresh: this.triggerRefresh,
            ),
          ),
        ],
      ),
    );
  }
}

class _WalletAppBar extends StatelessWidget implements PreferredSizeWidget {
  const _WalletAppBar({
    required this.provisionService,
    required this.onOpenDrawer,
    required this.isRefreshing,
    required this.triggerRefresh,
    required this.backgroundErrorService,
  });

  final ProvisionService provisionService;
  final VoidCallback onOpenDrawer;
  final ValueListenable<bool> isRefreshing;
  final VoidCallback triggerRefresh;
  final BackgroundErrorService backgroundErrorService;

  @override
  Size get preferredSize => const Size.fromHeight(kToolbarHeight);

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<bool>(
      valueListenable: this.provisionService.shouldDisplayWarning,
      builder: (context, shouldDisplayWarning, child) => Stack(
        children: [
          AnimatedContainer(
            curve: Curves.easeInOut,
            duration: const Duration(milliseconds: 500),
            color: shouldDisplayWarning
                ? LxColors.warningBackground
                : LxColors.background,
          ),
          AppBar(
            elevation: 0.0,
            shadowColor: Colors.transparent,
            surfaceTintColor: Colors.transparent,
            backgroundColor: Colors.transparent,
            leading: IconButton(
              icon: const Icon(LxIcons.menu),
              onPressed: this.onOpenDrawer,
            ),
            actions: [
              if (!shouldDisplayWarning)
                BackgroundErrorButton(
                  hasErrors: this.backgroundErrorService.shouldDisplayErrors,
                  onTap: () =>
                      _errorDialogBuilder(context, this.backgroundErrorService),
                ),
              LxRefreshButton(
                isRefreshing: this.isRefreshing,
                triggerRefresh: this.triggerRefresh,
              ),
              const SizedBox(width: Space.s100),
            ],
            flexibleSpace: Align(
              alignment: Alignment.bottomCenter,
              child: AnimatedOpacity(
                duration: const Duration(milliseconds: 500),
                curve: Curves.easeInOut,
                opacity: shouldDisplayWarning ? 1.0 : 0.0,
                child: NotificationTab(),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class BackgroundErrorListEntry extends StatefulWidget {
  const BackgroundErrorListEntry({
    super.key,
    required this.error,
    required this.onIgnore,
    required this.errorDateUpdates,
  });

  final BackgroundError error;
  final VoidCallback onIgnore;
  final DateTimeNotifier errorDateUpdates;

  @override
  State<BackgroundErrorListEntry> createState() =>
      _BackgroundErrorListEntryState();
}

class _BackgroundErrorListEntryState extends State<BackgroundErrorListEntry> {
  bool _isExpanded = false;

  String get _errorKindName {
    return switch (this.widget.error.kind) {
      BackgroundErrorKind.nodeInfo => "Node info",
      BackgroundErrorKind.fiatRates => "Fiat rates",
      BackgroundErrorKind.paymentSync => "Payment sync",
    };
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        ListTile(
          onTap: () =>
              this.setState(() => this._isExpanded = !this._isExpanded),
          contentPadding: const EdgeInsets.symmetric(
            horizontal: Space.s0,
            vertical: Space.s0,
          ),
          horizontalTitleGap: Space.s200,
          visualDensity: VisualDensity.standard,
          dense: true,
          title: Row(
            mainAxisAlignment: MainAxisAlignment.start,
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Expanded(
                child: Text(
                  this._errorKindName,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: Fonts.fontUI.copyWith(
                    fontSize: Fonts.size300,
                    color: LxColors.fgSecondary,
                    fontVariations: [Fonts.weightMedium],
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.only(left: Space.s200),
                child: ValueListenableBuilder(
                  valueListenable: this.widget.errorDateUpdates,
                  builder: (context, now, child) {
                    return Text(
                      date_format.formatDateCompact(
                            then: this.widget.error.timestamp,
                            now: now,
                          ) ??
                          "",
                      maxLines: 1,
                      textAlign: TextAlign.end,
                      style: Fonts.fontUI.copyWith(
                        fontSize: Fonts.size200,
                        color: LxColors.fgTertiary,
                      ),
                    );
                  },
                ),
              ),
            ],
          ),
          subtitle: this._isExpanded
              ? Padding(
                  padding: const EdgeInsets.only(top: Space.s200),
                  child: Text(
                    this.widget.error.message,
                    style: Fonts.fontUI.copyWith(
                      fontSize: Fonts.size200,
                      color: LxColors.grey500,
                    ),
                  ),
                )
              : null,
          trailing: Icon(
            this._isExpanded ? LxIcons.expandUpSmall : LxIcons.expandDownSmall,
            size: Fonts.size400,
            color: LxColors.fgTertiary,
          ),
        ),
        if (this._isExpanded)
          Padding(
            padding: const EdgeInsets.only(
              left: Space.s850,
              right: Space.s0,
              top: Space.s200,
              bottom: Space.s300,
            ),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                LxFilledButton(
                  onTap: () {
                    this.widget.onIgnore();
                    this.setState(() => _isExpanded = false);
                  },
                  label: const Text(
                    "Dismiss",
                    style: TextStyle(fontSize: Fonts.size200),
                  ),
                  style: ButtonStyle(
                    padding: WidgetStateProperty.all(
                      const EdgeInsets.symmetric(
                        horizontal: Space.s300,
                        vertical: Space.s200,
                      ),
                    ),
                    minimumSize: WidgetStateProperty.all(Size.zero),
                  ),
                ),
                const SizedBox(width: Space.s200),
                LxFilledButton.strong(
                  onTap: () {
                    LxClipboard.copyTextWithFeedback(
                      context,
                      this.widget.error.message,
                    );
                  },
                  label: const Text(
                    "Copy",
                    style: TextStyle(fontSize: Fonts.size200),
                  ),
                  style: ButtonStyle(
                    padding: WidgetStateProperty.all(
                      const EdgeInsets.symmetric(
                        horizontal: Space.s300,
                        vertical: Space.s200,
                      ),
                    ),
                    minimumSize: WidgetStateProperty.all(Size.zero),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}

/// Notification message used a flexibleSpace in [Scaffold.appBar].
class NotificationTab extends StatelessWidget {
  const NotificationTab({super.key});

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      height: Space.s700,
      color: Colors.transparent,
      padding: const EdgeInsets.only(top: Space.s100),
      child: Column(
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.center,
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text.rich(
                TextSpan(
                  style: Fonts.fontUI.copyWith(
                    fontSize: Fonts.size200,
                    color: LxColors.grey300,
                    fontVariations: [Fonts.weightMedium],
                  ),
                  children: [
                    WidgetSpan(
                      child: Icon(
                        LxIcons.nodeInfo,
                        size: Fonts.size400,
                        color: LxColors.grey300,
                      ),
                    ),
                    TextSpan(text: " Could not connect to node."),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: Space.s100),
          const Text(
            "Currently in offline mode. Try again later.",
            style: TextStyle(
              fontSize: Fonts.size100,
              color: LxColors.grey300,
              fontVariations: [Fonts.weightMedium],
            ),
          ),
        ],
      ),
    );
  }
}

Future<void> _errorDialogBuilder(
  BuildContext context,
  BackgroundErrorService service,
) {
  final nowTicker = DateTimeNotifier(period: const Duration(seconds: 30));
  return showDialog<void>(
    context: context,
    builder: (BuildContext context) {
      return Dialog(
        backgroundColor: LxColors.background,
        elevation: 0.0,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(LxRadius.r300),
        ),
        child: Container(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.of(context).size.height * 0.7,
          ),
          padding: const EdgeInsets.symmetric(
            horizontal: Space.s400,
            vertical: Space.s400,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const HeadingText(text: "Background errors"),
              const SizedBox(height: Space.s200),
              const Text(
                "A background task errored. This is usually temporary.",
                style: TextStyle(
                  fontSize: Fonts.size300,
                  color: LxColors.grey600,
                ),
              ),
              const SizedBox(height: Space.s400),
              Flexible(
                child: ValueListenableBuilder<List<BackgroundError>>(
                  valueListenable: service.errors,
                  builder: (context, errors, _) {
                    final sortedErrors = errors.toList()
                      ..sort((a, b) => b.timestamp.compareTo(a.timestamp));

                    return ListView.builder(
                      shrinkWrap: true,
                      itemCount: sortedErrors.length,
                      itemBuilder: (context, index) {
                        return BackgroundErrorListEntry(
                          errorDateUpdates: nowTicker,
                          error: sortedErrors[index],
                          onIgnore: () {
                            service.ignore(sortedErrors[index]);
                            if (service.errors.value.isEmpty) {
                              Navigator.of(context).pop();
                            }
                          },
                        );
                      },
                    );
                  },
                ),
              ),
              const SizedBox(height: Space.s400),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  LxFilledButton(
                    onTap: () {
                      Navigator.of(context).pop();
                      service.ignoreAll();
                    },
                    label: const Text(
                      "Dismiss all",
                      style: TextStyle(fontSize: Fonts.size200),
                    ),
                    style: ButtonStyle(
                      padding: WidgetStateProperty.all(
                        const EdgeInsets.symmetric(
                          horizontal: Space.s300,
                          vertical: Space.s200,
                        ),
                      ),
                      minimumSize: WidgetStateProperty.all(Size.zero),
                    ),
                  ),
                  const SizedBox(width: Space.s200),
                  LxFilledButton.strong(
                    onTap: () {
                      Navigator.of(context).pop();
                    },
                    label: const Text(
                      "Ok",
                      style: TextStyle(fontSize: Fonts.size200),
                    ),
                    style: ButtonStyle(
                      padding: WidgetStateProperty.all(
                        const EdgeInsets.symmetric(
                          horizontal: Space.s300,
                          vertical: Space.s200,
                        ),
                      ),
                      minimumSize: WidgetStateProperty.all(Size.zero),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      );
    },
    // Dispose the ticker when the widget is disposed.
  ).then((_) => nowTicker.dispose());
}

/// The expandable side drawer on the [WalletPage]. Opens with the burger menu
/// in the [AppBar].
class WalletDrawer extends StatelessWidget {
  const WalletDrawer({
    super.key,
    required this.config,
    required this.humanBitcoinAddressService,
    this.onSettingsMenuPressed,
    // this.onBackupPressed,
    // this.onSecurityPressed,
    // this.onSupportPressed,
    this.onChannelsMenuPressed,
    this.onNodeInfoMenuPressed,
    this.onDebugMenuPressed,
    this.onClientsMenuPressed,
    this.onSecurityMenuPressed,
    this.onDocsMenuPressed,
    this.onProfileMenuPressed,
    // this.onInvitePressed,
  });

  final Config config;
  final HumanBitcoinAddressService humanBitcoinAddressService;

  final VoidCallback? onSettingsMenuPressed;
  // final VoidCallback? onBackupPressed;
  // final VoidCallback? onSecurityPressed;
  // final VoidCallback? onSupportPressed;
  final VoidCallback? onChannelsMenuPressed;
  final VoidCallback? onNodeInfoMenuPressed;
  final VoidCallback? onDebugMenuPressed;
  final VoidCallback? onClientsMenuPressed;
  final VoidCallback? onSecurityMenuPressed;
  final VoidCallback? onDocsMenuPressed;
  final VoidCallback? onProfileMenuPressed;
  // final VoidCallback? onInvitePressed;

  @override
  Widget build(BuildContext context) {
    final systemBarHeight = MediaQuery.of(context).padding.top;

    return Drawer(
      child: Padding(
        padding: EdgeInsets.only(top: systemBarHeight),
        child: CustomScrollView(
          slivers: [
            SliverList(
              delegate: SliverChildListDelegate([
                // X - close
                DrawerListItem(
                  icon: LxIcons.close,
                  onTap: () => Scaffold.of(context).closeDrawer(),
                ),

                DrawerListItem(
                  title: "Channels",
                  icon: LxIcons.openCloseChannel,
                  onTap: this.onChannelsMenuPressed,
                ),
                DrawerListItem(
                  title: "Node info",
                  icon: LxIcons.nodeInfo,
                  onTap: this.onNodeInfoMenuPressed,
                ),
                DrawerListItem(
                  title: "Client credentials",
                  icon: LxIcons.sdk,
                  onTap: this.onClientsMenuPressed,
                ),
                DrawerListItem(
                  title: "Security",
                  icon: LxIcons.security,
                  onTap: this.onSecurityMenuPressed,
                ),
                DrawerListItem(
                  title: "Settings",
                  icon: LxIcons.settings,
                  onTap: this.onSettingsMenuPressed,
                ),
                // TODO(phlip9): impl
                // // * Backup
                // // * Support
                // DrawerListItem(
                //   title: "Backup",
                //   icon: LxIcons.backup,
                //   onTap: this.onBackupPressed,
                // ),
                // DrawerListItem(
                //   title: "Support",
                //   icon: LxIcons.support,
                //   onTap: this.onSupportPressed,
                // ),

                // TODO(phlip9): impl
                // // < Invite Friends >
                // Padding(
                //   padding: const EdgeInsets.symmetric(horizontal: Space.s500),
                //   child: LxOutlinedButton(
                //     // TODO(phlip9): we use a closure to see button w/o disabled
                //     // styling. remove extra closure when real functionality exists.
                //     onTap: () => this.onInvitePressed?.call(),
                //     label: const Text("Invite Friends"),
                //   ),
                // ),
                // const SizedBox(height: Space.s600),
              ]),
            ),
            // Bottom section (you@lexe.app + social buttons + version)
            SliverFillRemaining(
              hasScrollBody: false,
              child: Column(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  ValueListenableBuilder(
                    valueListenable:
                        this.humanBitcoinAddressService.humanBitcoinAddress,
                    builder: (context, humanBitcoinAddress, child) {
                      return DrawerProfile(
                        onEditProfilePressed: this.onProfileMenuPressed,
                        humanBitcoinAddress: humanBitcoinAddress,
                      );
                    },
                  ),

                  const SizedBox(height: Space.s500),
                  const Divider(
                    height: 1.0,
                    color: LxColors.grey700,
                    indent: 100,
                    endIndent: 100,
                  ),

                  const SizedBox(height: Space.s500),
                  // Social media links row
                  Row(
                    mainAxisAlignment: MainAxisAlignment.center,
                    spacing: Space.s100,
                    children: [
                      IconButton(
                        onPressed: () => url.open("https://lexe.app"),
                        icon: const Icon(LxIcons.website, size: Fonts.size600),
                        color: LxColors.foreground,
                      ),
                      IconButton(
                        onPressed: () => this.onDocsMenuPressed?.call(),
                        icon: const Icon(LxIcons.docs, size: Fonts.size600),
                        color: LxColors.foreground,
                      ),
                      IconButton(
                        onPressed: () => url.open("https://x.com/lexeapp"),
                        icon: const Icon(LxIcons.x, size: Fonts.size600),
                        color: LxColors.foreground,
                      ),
                      IconButton(
                        onPressed: () =>
                            url.open("https://discord.gg/zybuBYgdbr"),
                        icon: const Icon(LxIcons.discord, size: Fonts.size600),
                        color: LxColors.foreground,
                      ),
                      IconButton(
                        onPressed: () =>
                            url.open("https://github.com/lexe-app/lexe-public"),
                        icon: const Icon(LxIcons.github, size: Fonts.size600),
                        color: LxColors.foreground,
                      ),
                    ],
                  ),
                  const SizedBox(height: Space.s300),

                  // Show currently installed app version.
                  // ex: "Lexe · v0.6.2+5"
                  FutureBuilder(
                    future: UserAgent.fromPlatform(),
                    builder: (context, out) {
                      final userAgent = out.data ?? UserAgent.dummy();
                      return MultiTapDetector(
                        onMultiTapDetected: () => this.onDebugMenuPressed!(),
                        child: Text(
                          "${userAgent.appName} · v${userAgent.version}",
                          textAlign: TextAlign.center,
                          style: Fonts.fontUI.copyWith(
                            color: LxColors.grey600,
                            fontSize: Fonts.size200,
                          ),
                        ),
                      );
                    },
                  ),
                  const SizedBox(height: Space.s500),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

enum DrawerHbaStatus { error, claimed, updatable }

class DrawerProfile extends StatelessWidget {
  const DrawerProfile({
    super.key,
    this.onEditProfilePressed,
    this.humanBitcoinAddress,
  });
  final VoidCallback? onEditProfilePressed;
  final GetHumanBitcoinAddressResponse? humanBitcoinAddress;

  DrawerHbaStatus get status {
    if (this.humanBitcoinAddress == null) {
      return DrawerHbaStatus.error;
    }

    if (this.humanBitcoinAddress?.updatable == true) {
      return DrawerHbaStatus.updatable;
    }

    return DrawerHbaStatus.claimed;
  }

  /// If `humanBitcoinAddress` is null, we haven't checked in the backend yet,
  /// or some other error reading db happened. So we can't update the username.
  bool get isUpdatable =>
      this.humanBitcoinAddress != null &&
      this.humanBitcoinAddress?.updatable == true;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      width: double.infinity,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          switch (this.status) {
            DrawerHbaStatus.error => const SizedBox(),
            _ => Text(
              "Human Bitcoin Address",
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size300,
                color: LxColors.grey600,
              ),
            ),
          },
          const SizedBox(height: Space.s200),
          switch (this.status) {
            DrawerHbaStatus.error => const SizedBox(),
            DrawerHbaStatus.claimed => ClaimedHba(
              humanBitcoinAddress: this.humanBitcoinAddress!,
              showEditButton: false,
            ),
            DrawerHbaStatus.updatable => ClaimedHba(
              humanBitcoinAddress: this.humanBitcoinAddress!,
              showEditButton: true,
              onTapEdit: this.onEditProfilePressed,
            ),
          },
        ],
      ),
    );
  }
}

class ClaimedHba extends StatelessWidget {
  const ClaimedHba({
    super.key,
    required this.humanBitcoinAddress,
    required this.showEditButton,
    this.onTapEdit,
  });
  final GetHumanBitcoinAddressResponse humanBitcoinAddress;
  final bool showEditButton;
  final VoidCallback? onTapEdit;

  String get username => this.humanBitcoinAddress.username;
  String get emailLikeUsername => this.humanBitcoinAddress.lightningAddress;
  String get displayUsername => this.humanBitcoinAddress.humanBitcoinAddress;

  double get fontSize {
    return switch (this.username.length) {
      <= 8 => Fonts.size600,
      <= 12 => Fonts.size500,
      <= 16 => Fonts.size400,
      <= 20 => Fonts.size300,
      <= 24 => Fonts.size200,
      _ => Fonts.size200,
    };
  }

  ButtonStyle get actionButtonStyle => ButtonStyle(
    padding: WidgetStateProperty.all(const EdgeInsets.all(Space.s200)),
    minimumSize: WidgetStateProperty.all(const Size(40, 40)),
    textStyle: WidgetStateProperty.all(
      const TextStyle(fontSize: Fonts.size100, color: LxColors.fgSecondary),
    ),
  );

  double get actionButtonIconSize => Fonts.size300;

  Future<void> onTapShare(BuildContext context) async {
    await LxShare.shareHumanBitcoinAddress(context, this.displayUsername);
  }

  void onTapCopy(BuildContext context) {
    Navigator.of(context, rootNavigator: true).pop();
    LxClipboard.copyTextWithFeedback(context, this.emailLikeUsername);
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        Text(
          this.displayUsername,
          style: Fonts.fontUI.copyWith(
            fontSize: this.fontSize,
            fontVariations: [Fonts.weightMedium],
            color: LxColors.foreground,
          ),
        ),
        const SizedBox(height: Space.s300),
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: Space.s100),
              child: FilledButton(
                onPressed: () => this.onTapCopy(context),
                style: this.actionButtonStyle,
                child: Icon(LxIcons.copy, size: this.actionButtonIconSize),
              ),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: Space.s100),
              child: FilledButton(
                onPressed: () => this.onTapShare(context),
                style: this.actionButtonStyle,
                child: Icon(LxIcons.share, size: this.actionButtonIconSize),
              ),
            ),
            if (this.showEditButton)
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: Space.s100),
                child: FilledButton(
                  onPressed: this.onTapEdit,
                  style: this.actionButtonStyle,
                  child: Icon(LxIcons.edit, size: this.actionButtonIconSize),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

class DrawerListItem extends StatelessWidget {
  const DrawerListItem({super.key, this.title, this.icon, this.onTap});

  final String? title;
  final IconData? icon;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: Space.s500),
      horizontalTitleGap: Space.s200,
      visualDensity: VisualDensity.standard,
      dense: false,
      leading: (this.icon != null)
          ? Icon(this.icon!, color: LxColors.foreground, size: Fonts.size700)
          : null,
      title: (this.title != null)
          ? Text(
              this.title!,
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size400,
                fontVariations: [Fonts.weightMedium],
              ),
            )
          : null,
      onTap: this.onTap,
    );
  }
}

class BalanceWidget extends StatelessWidget {
  const BalanceWidget({
    super.key,
    required this.settings,
    required this.state,
    required this.onOpenChannelsPage,
  });

  final LxSettings settings;
  final BalanceState state;
  final VoidCallback onOpenChannelsPage;

  /// Toggle expanding the sub-balances drop down
  void toggleSplitBalancesExpanded() {
    final value = this.settings.showSplitBalances.value ?? false;
    this.settings.update(Settings(showSplitBalances: !value)).unwrap();
  }

  @override
  Widget build(BuildContext context) {
    final totalSats = this.state.totalSats();
    final totalSatsStyle = Fonts.fontUI.copyWith(
      fontSize: Fonts.size300,
      color: LxColors.grey700,
      fontVariations: [Fonts.weightMedium],
    );
    final totalSatsOrPlaceholder = (totalSats != null)
        ? Text(
            currency_format.formatSatsAmount(totalSats),
            style: totalSatsStyle,
          )
        : FilledTextPlaceholder(
            width: Space.s900,
            color: LxColors.background,
            style: totalSatsStyle,
          );

    final totalFiat = this.state.totalFiat();
    final totalFiatStyle = Fonts.fontUI.copyWith(
      color: LxColors.foreground,
      fontSize: Fonts.size800,
      fontVariations: [Fonts.weightMedium],
      letterSpacing: -0.5,
    );
    final totalFiatOrPlaceholder = (totalFiat != null)
        ? SplitAmountText(
            amount: totalFiat.amount,
            fiatName: totalFiat.fiat,
            style: totalFiatStyle,
            textAlign: TextAlign.end,
          )
        : FilledTextPlaceholder(
            width: Space.s1000,
            color: LxColors.background,
            style: totalFiatStyle,
          );

    const iconSize = Space.s500;
    const iconColor = LxColors.fgSecondary;
    const iconBg = LxColors.background;
    final icon = ValueListenableBuilder(
      valueListenable: this.settings.showSplitBalances,
      builder: (context, showSplitBalances, child) =>
          (showSplitBalances ?? false)
          ? const ListIcon(
              Icon(LxIcons.expandUpSmall, size: iconSize, color: iconColor),
              background: iconBg,
            )
          : ListIcon(
              Transform.translate(
                offset: const Offset(0.0, 2.0),
                child: const Icon(
                  LxIcons.expandDownSmall,
                  size: iconSize,
                  color: iconColor,
                ),
              ),
              background: iconBg,
            ),
    );

    final totalBalance = Padding(
      padding: const EdgeInsets.symmetric(horizontal: Space.s400),
      child: Material(
        borderRadius: BorderRadius.circular(LxRadius.r400),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: this.toggleSplitBalancesExpanded,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              Space.s500,
              Space.s500,
              Space.s600,
              Space.s500,
            ),
            // Use a stack here so the amount text can span the full box and
            // occlude the icon. For large denomination currencies, this should
            // leave us enough space.
            child: Stack(
              children: [
                // v / ^ - expand/collapse icon
                Positioned(
                  bottom: 0.0,
                  left: 0.0,
                  child: Transform.translate(
                    offset: const Offset(0.0, 2.0),
                    child: icon,
                  ),
                ),
                // total balance
                Row(
                  mainAxisSize: MainAxisSize.max,
                  mainAxisAlignment: MainAxisAlignment.end,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        mainAxisAlignment: MainAxisAlignment.start,
                        crossAxisAlignment: CrossAxisAlignment.end,
                        children: [
                          totalFiatOrPlaceholder,
                          const SizedBox(height: Space.s100),
                          totalSatsOrPlaceholder,
                        ],
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );

    final subBalances = ValueListenableBuilder(
      valueListenable: this.settings.showSplitBalances,
      builder: (context, showSplitBalances, child) =>
          (showSplitBalances ?? false) ? child! : const SizedBox(),
      child: Stack(
        alignment: Alignment.center,
        children: <Widget>[
          // LN/BTC sub balances
          GestureDetector(
            onTap: this.onOpenChannelsPage,
            child: Padding(
              padding: const EdgeInsets.only(
                left: Space.s400 + Space.s500,
                right: Space.s400 + Space.s600 + 1.0,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  SubBalanceRow(
                    kind: BalanceKind.lightning,
                    balance: this.state,
                  ),
                  const SizedBox(height: Space.s200),
                  SubBalanceRow(kind: BalanceKind.onchain, balance: this.state),
                ],
              ),
            ),
          ),
          // ↑↓ - Open/close channel button on the right
          Positioned(
            child: Align(
              alignment: Alignment.centerRight,
              child: Padding(
                padding: const EdgeInsets.only(right: 2.0),
                child: IconButton(
                  onPressed: this.onOpenChannelsPage,
                  // Rotate the icon so it's up/down and not left/right.
                  // Doesn't seem to be a vertical variant of this icon...
                  icon: Transform.rotate(
                    angle: 0.5 * math.pi,
                    child: const Icon(
                      LxIcons.openCloseChannel,
                      color: LxColors.fgSecondary,
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );

    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        totalBalance,
        const SizedBox(height: Space.s300),
        subBalances,
      ],
    );
  }
}

class WalletActions extends StatelessWidget {
  const WalletActions({
    super.key,
    this.onScanPressed,
    this.onSendPressed,
    this.onReceivePressed,
    this.onBuyPressed,
  });

  final VoidCallback? onScanPressed;
  final VoidCallback? onSendPressed;
  final VoidCallback? onReceivePressed;
  final VoidCallback? onBuyPressed;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        WalletActionButton(
          onPressed: this.onScanPressed,
          icon: LxIcons.scan,
          label: "Scan",
        ),
        const SizedBox(width: Space.s300),
        WalletActionButton(
          onPressed: this.onSendPressed,
          icon: LxIcons.send,
          label: "Send",
        ),
        const SizedBox(width: Space.s300),
        WalletActionButton(
          onPressed: this.onReceivePressed,
          icon: LxIcons.receive,
          label: "Receive",
        ),
        const SizedBox(width: Space.s300),
        WalletActionButton(
          onPressed: this.onBuyPressed,
          icon: LxIcons.add,
          label: "Buy",
        ),
      ],
    );
  }
}

class WalletActionButton extends StatelessWidget {
  const WalletActionButton({
    super.key,
    required this.onPressed,
    required this.icon,
    required this.label,
  });

  final VoidCallback? onPressed;
  final IconData icon;
  final String label;

  @override
  Widget build(BuildContext context) {
    final bool isDisabled = (this.onPressed == null);

    return Column(
      children: [
        FilledButton(
          onPressed: this.onPressed,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10.0),
            child: Icon(this.icon, size: Fonts.size700),
          ),
        ),
        const SizedBox(height: Space.s400),
        Text(
          this.label,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size300,
            color: (!isDisabled) ? LxColors.foreground : LxColors.grey725,
            fontVariations: [Fonts.weightSemiBold],
          ),
        ),
      ],
    );
  }
}

/// A tappable card banner with an icon, title, and subtitle.
///
/// Used for wallet funding state CTAs on the wallet page.
class WalletBanner extends StatelessWidget {
  const WalletBanner({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.onTap,
  });

  /// Banner for NonFunded state: prompt user to fund their wallet.
  const WalletBanner.nonFunded({super.key, required this.onTap})
    : icon = LxIcons.lightning,
      title = "Fund your wallet",
      subtitle = "Receive your first deposit";

  /// Banner for OnChainDeposited state: prompt user to open a channel.
  const WalletBanner.onChainDeposited({super.key, required this.onTap})
    : icon = LxIcons.openCloseChannel,
      title = "Open a channel",
      subtitle = "Use your on-chain funds on Lightning";

  /// Banner for ChannelOpening state: inform user channel is being opened.
  const WalletBanner.channelOpening({super.key, required this.onTap})
    : icon = LxIcons.pendingBadge,
      title = "Channel is opening",
      subtitle = "Waiting for blockchain confirmation";

  /// Banner for ChannelReserveNotMet state: prompt user to add more funds.
  const WalletBanner.channelReserveNotMet({super.key, required this.onTap})
    : icon = LxIcons.lightning,
      title = "Add more funds",
      subtitle = "Receive more to cover reserve and start sending";

  final IconData icon;
  final String title;
  final String subtitle;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: Space.s400),
      child: Material(
        color: LxColors.grey1000,
        borderRadius: BorderRadius.circular(LxRadius.r400),
        child: InkWell(
          onTap: this.onTap,
          borderRadius: BorderRadius.circular(LxRadius.r400),
          child: Padding(
            padding: const EdgeInsets.all(Space.s400),
            child: Row(
              children: [
                // Icon
                Container(
                  width: 40,
                  height: 40,
                  decoration: BoxDecoration(
                    color: LxColors.moneyGoUp.withValues(alpha: 0.1),
                    borderRadius: BorderRadius.circular(LxRadius.r300),
                  ),
                  child: Icon(this.icon, size: 20, color: LxColors.moneyGoUp),
                ),
                const SizedBox(width: Space.s300),

                // Text content
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        this.title,
                        style: Fonts.fontUI.copyWith(
                          fontSize: Fonts.size300,
                          fontVariations: [Fonts.weightSemiBold],
                          color: LxColors.foreground,
                        ),
                      ),
                      const SizedBox(height: Space.s100),
                      Text(
                        this.subtitle,
                        style: Fonts.fontUI.copyWith(
                          fontSize: Fonts.size200,
                          color: LxColors.fgSecondary,
                          height: 1.3,
                        ),
                      ),
                    ],
                  ),
                ),

                // Chevron
                const Icon(LxIcons.next, size: 20, color: LxColors.fgTertiary),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Situational hints to the user on the wallet page.
/// 1. When the user has zero funds, prompt them to receive via Lightning.
/// 2. When the user has only on-chain funds, prompt them to open a channel.
///
/// Used when the `showWalletBanners` feature flag is OFF.
// TODO(phlip9): make this dismissable.
class WalletHints extends StatelessWidget {
  const WalletHints({
    super.key,
    required this.balanceState,
    required this.onOpenChannelPage,
  });

  final BalanceState balanceState;
  final VoidCallback onOpenChannelPage;

  Widget? buildChild() {
    final balance = this.balanceState.balanceSats;
    // Haven't finished loading yet, don't know whether to show hints.
    if (balance == null) return null;

    // Zero funds, prompt user to receive
    if (balance.totalSats == 0) {
      return this.buildZeroBalanceHint();
    }

    // Only on-chain funds, prompt user to open a channel
    // TODO(phlip9): use num channels == 0?
    if (balance.onchainSats > 0 && balance.lightningSats == 0) {
      return this.buildOnChainOnlyHint();
    }

    return null;
  }

  /// Hint for completely fresh wallet with zero balance, prompt user to receive
  /// via Lightning.
  Widget buildZeroBalanceHint() {
    return const WalletHintBox(
      child: Text.rich(
        TextSpan(
          children: [
            TextSpan(text: "It looks like you don't have any funds yet!\n"),
            TextSpan(text: "Tap "),
            TextSpan(
              text: "Receive",
              style: TextStyle(fontVariations: [Fonts.weightSemiBold]),
            ),
            TextSpan(text: " to accept your first Lightning payment.\n"),
            WidgetSpan(child: SizedBox(height: Space.s550)),
            TextSpan(
              text: "All just-in-time channel opens are currently free!",
            ),
          ],
        ),
        style: hintStyle,
      ),
    );
  }

  /// Hint for on-chain only wallet, prompt user to open a channel.
  Widget buildOnChainOnlyHint() {
    return WalletHintBox(
      child: Text.rich(
        TextSpan(
          children: [
            const TextSpan(text: "You only have on-chain funds.\n"),
            const TextSpan(text: "To send Lightning payments, "),
            TextSpan(
              text: "open a channel!",
              style: const TextStyle(
                decoration: TextDecoration.underline,
                decorationColor: LxColors.grey600,
              ),
              recognizer: TapGestureRecognizer()
                ..onTap = this.onOpenChannelPage,
            ),
          ],
        ),
        style: hintStyle,
      ),
    );
  }

  static const TextStyle hintStyle = TextStyle(
    color: LxColors.grey550,
    fontSize: Fonts.size200,
    height: 1.4,
  );

  @override
  Widget build(BuildContext context) => AnimatedSwitcher(
    duration: const Duration(milliseconds: 250),
    child: this.buildChild(),
  );
}

class WalletHintBox extends StatelessWidget {
  const WalletHintBox({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(
      Space.s450,
      Space.s500,
      Space.s450,
      Space.s200,
    ),
    child: ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 320.0),
      child: this.child,
    ),
  );
}

enum PaymentsListFilter {
  all,
  pending,
  pendingNotJunk,
  finalized,
  finalizedNotJunk;

  String asTitle() => switch (this) {
    all => "Payments",
    pending => "Pending",
    pendingNotJunk => "Pending",
    finalized => "Completed",
    finalizedNotJunk => "Completed",
  };
}

typedef PaymentTapCallback =
    void Function(
      PaymentCreatedIndex paymentCreatedIndex,
      PaymentSource paymentSource,
    );

class SliverPaymentsList extends StatefulWidget {
  const SliverPaymentsList({
    super.key,
    required this.app,
    required this.settings,
    required this.filter,
    required this.onPaymentTap,
    required this.triggerRefresh,
  });

  final AppHandle app;
  final LxSettings settings;
  final PaymentsListFilter filter;
  final PaymentTapCallback onPaymentTap;
  final VoidCallback triggerRefresh;

  @override
  State<SliverPaymentsList> createState() => _SliverPaymentsListState();
}

class _SliverPaymentsListState extends State<SliverPaymentsList> {
  // When this ticks every 30 sec, all the payments' createdAt label should
  // update. All the payment times should also update at the same time, which is
  // why they all share the same ticker, hoisted up here to the parent list
  // widget.
  final DateTimeNotifier paymentDateUpdates = DateTimeNotifier(
    period: const Duration(seconds: 30),
  );

  @override
  void dispose() {
    this.paymentDateUpdates.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final int paymentKindCount = switch (this.widget.filter) {
      PaymentsListFilter.all => this.widget.app.getNumPayments(),
      PaymentsListFilter.pending => this.widget.app.getNumPendingPayments(),
      PaymentsListFilter.pendingNotJunk =>
        this.widget.app.getNumPendingNotJunkPayments(),
      PaymentsListFilter.finalized => this.widget.app.getNumFinalizedPayments(),
      PaymentsListFilter.finalizedNotJunk =>
        this.widget.app.getNumFinalizedNotJunkPayments(),
    };
    // info("build SliverPaymentsList: filter: ${this.widget.filter}, "
    //     "paymentKindCount: $paymentKindCount");

    final numHeaders = switch (paymentKindCount) {
      > 0 => 1,
      _ => 0,
    };
    final childCount = paymentKindCount + numHeaders;

    return SliverFixedExtentList(
      itemExtent: Space.s800,
      delegate: SliverChildBuilderDelegate(
        childCount: childCount,
        (context, paymentPlusHeaderIdx) {
          if (paymentPlusHeaderIdx < numHeaders) {
            return Align(
              alignment: Alignment.bottomLeft,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: Space.s400,
                  vertical: Space.s200,
                ),
                child: Text(
                  this.widget.filter.asTitle(),
                  style: Fonts.fontUI.copyWith(
                    fontSize: Fonts.size200,
                    color: LxColors.fgTertiary,
                    fontVariations: [Fonts.weightMedium],
                  ),
                ),
              ),
            );
          }

          final scrollIdx = paymentPlusHeaderIdx - numHeaders;

          final ShortPayment? result = switch (this.widget.filter) {
            PaymentsListFilter.all =>
              this.widget.app.getShortPaymentByScrollIndex(
                scrollIdx: scrollIdx,
              ),
            PaymentsListFilter.pending =>
              this.widget.app.getPendingShortPaymentByScrollIndex(
                scrollIdx: scrollIdx,
              ),
            PaymentsListFilter.pendingNotJunk =>
              this.widget.app.getPendingNotJunkShortPaymentByScrollIndex(
                scrollIdx: scrollIdx,
              ),
            PaymentsListFilter.finalized =>
              this.widget.app.getFinalizedShortPaymentByScrollIndex(
                scrollIdx: scrollIdx,
              ),
            PaymentsListFilter.finalizedNotJunk =>
              this.widget.app.getFinalizedNotJunkShortPaymentByScrollIndex(
                scrollIdx: scrollIdx,
              ),
          };
          if (result == null) return null;

          final entry = PaymentsListEntry(
            payment: result,
            paymentDateUpdates: this.paymentDateUpdates,
            onTap: () => this.widget.onPaymentTap(
              result.index,
              PaymentSource.localDb(result.index),
            ),
          );

          // Swipe left to cancel a pending inbound invoice payment.
          if (!result.isCancelable) return entry;

          return Dismissible(
            key: ValueKey(result.index),
            direction: DismissDirection.endToStart,
            // A fast fling triggers the flow regardless of this threshold.
            dismissThresholds: const {DismissDirection.endToStart: 0.7},
            // A canceled payment stays in the list and flips to "failed" on
            // the next payments sync, so run the flow but never dismiss.
            confirmDismiss: (_) async {
              await cancelPaymentFlow(
                context: context,
                app: this.widget.app,
                settings: this.widget.settings,
                index: result.index,
                rail: result.kind.rail(),
                triggerRefresh: this.widget.triggerRefresh,
              );
              return false;
            },
            background: const ColoredBox(
              color: LxColors.errorText,
              child: Align(
                alignment: Alignment.centerRight,
                child: Padding(
                  padding: EdgeInsets.only(right: Space.s400),
                  child: Icon(LxIcons.close, color: LxColors.grey1000),
                ),
              ),
            ),
            child: entry,
          );
        },
        // findChildIndexCallback: (Key childKey) => this.app.getPaymentScrollIdxByPaymentId(childKey),
      ),
    );
  }
}

String formatFiatValue({
  required FiatRate? rate,
  required int? amountSats,
  required PaymentDirection direction,
}) {
  if (rate == null || amountSats == null) {
    return "";
  }

  final fiatValue = currency_format.satsToBtc(amountSats) * rate.rate;
  final sign = currency_format.directionToSign(direction);

  final NumberFormat currencyFormatter = NumberFormat.simpleCurrency(
    name: rate.fiat,
  );
  return "$sign${currencyFormatter.format(fiatValue)}";
}

class PaymentsListEntry extends StatelessWidget {
  PaymentsListEntry({
    required this.payment,
    required this.paymentDateUpdates,
    required this.onTap,
  }) : super(key: ValueKey<PaymentCreatedIndex>(payment.index));

  final VoidCallback onTap;
  final ValueListenable<DateTime> paymentDateUpdates;
  final ShortPayment payment;

  @override
  Widget build(BuildContext context) {
    final status = this.payment.status;
    final direction = this.payment.direction;
    final kind = this.payment.kind;
    final note = this.payment.noteOrDescription;

    // For receives, show amount received (excludes fees).
    // For sends, show total (amount sent + fees).
    // In theory, their sends + receives should add up to their wallet balance.
    final displaySats = switch (direction) {
      PaymentDirection.inbound => this.payment.amountSats,
      PaymentDirection.outbound => this.payment.totalSats,
      PaymentDirection.info => this.payment.amountSats,
    };

    final leadingIcon = PaymentListIcon(rail: kind.rail());

    // TODO(phlip9): figure out a heuristic to get the counterparty name.
    final String primaryStr = switch ((status, direction)) {
      (PaymentStatus.pending, PaymentDirection.inbound) => "Receiving payment",
      (PaymentStatus.pending, PaymentDirection.outbound) => "Sending payment",
      (_, PaymentDirection.inbound) => "You received",
      (_, PaymentDirection.outbound) => "You sent",
      (_, PaymentDirection.info) => switch (kind) {
        PaymentKind_WaivedChannelFee() => "Channel fee waived",
        PaymentKind_WaivedLiquidityFee() => "Liquidity fee waived",
        // Shouldn't happen with info direction.
        PaymentKind_Onchain() ||
        PaymentKind_Invoice() ||
        PaymentKind_Offer() ||
        PaymentKind_Spontaneous() ||
        PaymentKind_BuyCashApp() ||
        PaymentKind_LightningAddress() ||
        PaymentKind_HumanBitcoinAddress() ||
        PaymentKind_PartnerFeePayout() ||
        PaymentKind_AutoWithdrawOnchain() ||
        PaymentKind_ExclusiveAddress() ||
        PaymentKind_Unknown() => "(invalid)",
      },
    };

    // ex: "Receiving payment" (pending, inbound)
    // ex: "Sending payment" (pending, outbound)
    // ex: "You received" (finalized, inbound)
    // ex: "You sent" (finalized, outbound)
    final primaryText = Text(
      primaryStr,
      maxLines: 1,
      style: Fonts.fontUI.copyWith(
        fontSize: Fonts.size300,
        color: LxColors.fgSecondary,
        fontVariations: [Fonts.weightMedium],
      ),
    );

    // TODO(phlip9): display as BTC rather than sats depending on user
    //               preferences.
    // the weird unicode thing that isn't rendering is the BTC B currency symbol
    // "+₿0.00001230",

    final Color primaryValueColor = switch ((status, direction)) {
      // Failed payments use tertiary color regardless of direction.
      (PaymentStatus.failed, _) => LxColors.fgSecondary,
      // Info payments use tertiary color (neutral, no balance change).
      (_, PaymentDirection.info) => LxColors.fgTertiary,
      // Inbound payments use green to indicate money received.
      (_, PaymentDirection.inbound) => LxColors.moneyGoUp,
      // Outbound payments use secondary color.
      (_, PaymentDirection.outbound) => LxColors.fgSecondary,
    };

    final String amountSatsStr = (displaySats != null)
        ? currency_format.formatSatsAmount(
            displaySats,
            direction: direction,
            bitcoinSymbol: true,
          )
        : "";

    // ex: "" (certain niche cases w/ failed or pending LN invoice payments)
    // ex: "+45,000 sats"
    // ex: "-128 sats"
    final primaryValueText = Text(
      amountSatsStr,
      maxLines: 1,
      textAlign: TextAlign.end,
      style: Fonts.fontUI.copyWith(
        fontSize: Fonts.size200,
        color: primaryValueColor,
      ),
    );

    // ex: "Failed" (payment failed, no note)
    // ex: "Brunch with friends" (note only)
    // ex: "Failed · Funds from Boincase" (failed + note)
    final secondaryText = Text.rich(
      TextSpan(
        text: null,
        children: <TextSpan>[
          // prefix with "Failed" to indicate problem w/ payment.
          if (status == PaymentStatus.failed)
            const TextSpan(
              text: "Failed",
              style: TextStyle(
                color: LxColors.errorText,
                // fontVariations: [Fonts.weightMedium],
              ),
            ),
          // separator should only show if both sides are present
          if (status == PaymentStatus.failed && note != null)
            const TextSpan(text: " · "),
          if (note != null) TextSpan(text: note),
        ],
        style: Fonts.fontUI.copyWith(
          fontSize: Fonts.size200,
          color: LxColors.fgTertiary,
        ),
      ),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
    );

    // Wrap the "createdAt" text so that it updates every ~30 sec, not just
    // when we refresh.
    final createdAt = DateTime.fromMillisecondsSinceEpoch(
      this.payment.createdAt,
    );
    final secondaryDateText = ValueListenableBuilder(
      valueListenable: this.paymentDateUpdates,
      builder: (_, now, child) {
        final createdAtStr = date_format.formatDateCompact(
          then: createdAt,
          now: now,
        );

        // ex: "just now" (less than a min old)
        // ex: "10min"
        // ex: "Jun 16"
        // ex: "14h"
        return Text(
          createdAtStr ?? "",
          maxLines: 1,
          textAlign: TextAlign.end,
          style: Fonts.fontUI.copyWith(
            fontSize: Fonts.size200,
            color: LxColors.fgTertiary,
          ),
        );
      },
    );

    return ListTile(
      onTap: this.onTap,

      // list tile styling
      contentPadding: const EdgeInsets.symmetric(
        horizontal: Space.s400,
        vertical: Space.s0,
      ),
      horizontalTitleGap: Space.s200,
      visualDensity: VisualDensity.standard,
      dense: true,

      // actual content
      leading: leadingIcon,

      // NOTE: we use a Row() in `title` and `subtitle` instead of `trailing` so
      // that the text baselines align properly.
      title: Row(
        mainAxisAlignment: MainAxisAlignment.start,
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          Expanded(child: primaryText),
          Padding(
            padding: const EdgeInsets.only(left: Space.s200),
            child: primaryValueText,
          ),
        ],
      ),

      subtitle: Row(
        mainAxisAlignment: MainAxisAlignment.start,
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          Expanded(child: secondaryText),
          Padding(
            padding: const EdgeInsets.only(left: Space.s200),
            child: secondaryDateText,
          ),
        ],
      ),
    );
  }
}

class PaymentListIcon extends StatelessWidget {
  const PaymentListIcon({super.key, required this.rail});

  final PaymentRail rail;

  @override
  Widget build(BuildContext context) => this.rail.isLightning()
      ? const ListIcon.lightning()
      : const ListIcon.bitcoin();
}
