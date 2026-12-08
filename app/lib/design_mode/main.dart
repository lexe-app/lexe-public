// An alternate application entrypoint specifically for designing pages
// and components in isolation, without actually touching any real backends.

import 'dart:async' show TimeoutException, Timer, unawaited;
import 'dart:convert' show utf8;

import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart'
    show
        CloseChannelPreflightResponse,
        FeeEstimate,
        FiatRate,
        FiatRates,
        ListChannelsResponse,
        NodeInfo,
        OpenChannelPreflightResponse,
        PayInvoicePreflightResponse,
        PayOnchainPreflightResponse;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt;
import 'package:app_rs_dart/ffi/app.dart' show U8Array16;
import 'package:app_rs_dart/ffi/settings.dart' show WalletFundingState;
import 'package:app_rs_dart/ffi/types.dart'
    show
        AppUserInfo,
        BitcoinOrFiat,
        Budget,
        BudgetReset,
        BudgetResetInterval,
        ClaimMethod_LnurlWithdraw,
        ClientPaymentId,
        Config,
        CredentialRequest,
        GDriveStatus,
        Invoice,
        LnurlAuthAction,
        LnurlAuthRequest,
        LnurlPay,
        LnurlPayRequest,
        LnurlPayRequestMetadata,
        Offer,
        Onchain,
        Payment,
        PaymentDirection,
        PaymentKind_Invoice,
        PaymentMethod,
        PaymentStatus,
        RequesterDisplay,
        RootSeed,
        UserChannelId;
import 'package:app_rs_dart/ffi/types.ext.dart' show PaymentExt;
import 'package:app_rs_dart/lib.dart' show U8Array32;
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart'
    show MarkdownBody;
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/app_data.dart' show LxAppData;
import 'package:lexeapp/cfg.dart' as cfg;
import 'package:lexeapp/components.dart'
    show
        ErrorMessage,
        ErrorMessageSection,
        FilledTextPlaceholder,
        HeadingText,
        LoadingSpinnerModal,
        LxBackButton,
        LxFilledButton,
        LxOutlinedButton,
        MultistepFlow,
        ScrollableSinglePageBody,
        SplitAmountText,
        SubheadingText,
        SuccessCheckmarkModal,
        satsCode,
        showModalAsyncFlow;
import 'package:lexeapp/date_format.dart' as date_format;
import 'package:lexeapp/design_mode/mocks.dart' as mocks;
import 'package:lexeapp/feature_flags.dart' show FeatureFlags;
import 'package:lexeapp/gdrive_auth.dart'
    show
        GDriveAuth,
        GDriveServerAuthCode,
        MockGDriveRestoreCandidate,
        MockRootSeed;
import 'package:lexeapp/notifier_ext.dart';
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/app_load_error.dart' show AppLoadErrorPage;
import 'package:lexeapp/route/buy.dart' show BuyPage;
import 'package:lexeapp/route/change_backup_password.dart'
    show ChangeBackupPasswordPage;
import 'package:lexeapp/route/channels.dart'
    show ChannelBalanceBarRow, ChannelButton, ChannelsList, ChannelsPage;
import 'package:lexeapp/route/claim/page.dart' show ClaimPaymentPage;
import 'package:lexeapp/route/claim/state.dart'
    show
        ClaimReady_LnurlWithdraw,
        ClaimState_NeedAmount,
        ClaimState_NeedConfirm;
import 'package:lexeapp/route/clients.dart'
    show
        BudgetEditorController,
        ClientRole,
        ClientsPage,
        CreateClientBudgetPage,
        CreateClientFlow,
        CreateClientPage,
        CreateClientScopesPage,
        CreateClientSummaryPage,
        EditBudgetPage;
import 'package:lexeapp/route/close_channel.dart'
    show CloseChannelConfirmPage, CloseChannelPage;
import 'package:lexeapp/route/initial_deposit/page.dart'
    show InitialDepositPage, InitialDepositSuccessPage;
import 'package:lexeapp/route/landing.dart' show LandingPage;
import 'package:lexeapp/route/lexe_connect.dart' show LexeConnectPage;
import 'package:lexeapp/route/lnurl_auth.dart' show LnurlAuthPage;
import 'package:lexeapp/route/node_info.dart' show NodeInfoPage;
import 'package:lexeapp/route/onchain_descriptors.dart'
    show OnchainDescriptorsPage;
import 'package:lexeapp/route/open_channel.dart'
    show OpenChannelConfirmPage, OpenChannelPage;
import 'package:lexeapp/route/payment_detail.dart' show PaymentDetailPageInner;
import 'package:lexeapp/route/profile.dart' show EditHumanBitcoinAddressPage;
import 'package:lexeapp/route/receive/page.dart'
    show
        ReceiveInvoicePaymentEditPage,
        ReceiveOfferPaymentEditPage,
        ReceivePaymentPage,
        btcPageIdx;
import 'package:lexeapp/route/receive/state.dart'
    show AmountDescription, PaymentOfferKind;
import 'package:lexeapp/route/restore.dart'
    show
        RestoreChooseWalletPage,
        RestoreGDriveAuthPage,
        RestorePage,
        RestorePasswordPage,
        RestoreSeedPhrasePage;
import 'package:lexeapp/route/scan.dart' show ScanPage;
import 'package:lexeapp/route/security.dart' show SecurityPage, SeedPhrasePage;
import 'package:lexeapp/route/send/page.dart' show SendPaymentPage;
import 'package:lexeapp/route/send/state.dart'
    show
        PreflightedPayment_Invoice,
        PreflightedPayment_Onchain,
        SendFlowResult,
        SendState_NeedAmount,
        SendState_Preflighted;
import 'package:lexeapp/route/settings.dart'
    show AutoWithdrawPage, FiatCurrencyPage, SettingsPage;
import 'package:lexeapp/route/show_qr.dart' show ShowQrPage;
import 'package:lexeapp/route/signup.dart'
    show
        SignupBackupPasswordPage,
        SignupBackupSeedConfirmPage,
        SignupBackupSeedPage,
        SignupCtx,
        SignupGDriveAuthPage,
        SignupPage;
import 'package:lexeapp/route/uri/page.dart' show NeedUriPage, OpenUriPage;
import 'package:lexeapp/route/uri/state.dart' show NeedUriState;
import 'package:lexeapp/route/wallet.dart'
    show WalletActionButton, WalletBanner, WalletPage, WalletPageState;
import 'package:lexeapp/save_file.dart' as save_file;
import 'package:lexeapp/service/fiat_rates.dart' show FiatRateService;
import 'package:lexeapp/service/human_bitcoin_address.dart'
    show HumanBitcoinAddressService;
import 'package:lexeapp/service/node_info.dart' show NodeInfoService;
import 'package:lexeapp/service/provision.dart' show ProvisionService;
import 'package:lexeapp/service/user_settings.dart' show UserSettingsService;
import 'package:lexeapp/settings.dart' show LxSettings;
import 'package:lexeapp/stream_ext.dart';
import 'package:lexeapp/style.dart'
    show Fonts, LxColors, LxIcons, LxRadius, LxTheme, Space;
import 'package:lexeapp/types.dart' show BalanceState;
import 'package:lexeapp/uri_events.dart' show UriEvents;
import 'package:rxdart_ext/rxdart_ext.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();

  // Init native Rust ffi bindings.
  await app_rs_dart.init();

  // Initialize date formatting locale data for ALL locales.
  await date_format.initializeDateLocaleData();

  // Uncomment one to try designs with a different locale:
  Intl.defaultLocale = "en_US"; // English - USA
  // Intl.defaultLocale = "ar_EG"; // Arabic - Egypt
  // Intl.defaultLocale = "fr_FR"; // French - France
  // Intl.defaultLocale = "nb"; // Norwegian Bokmål

  Logger.init();

  final userAgent = await cfg.UserAgent.fromPlatform();
  final Config config = await cfg.buildTest(userAgent: userAgent);
  info("Test build config: $config");

  final uriEvents = await UriEvents.prod();

  runApp(
    MaterialApp(
      title: "Lexe App - Design Mode",
      color: LxColors.background,
      themeMode: ThemeMode.light,
      theme: LxTheme.light(),
      darkTheme: null,
      debugShowCheckedModeBanner: false,
      home: LexeDesignPage(config: config, uriEvents: uriEvents),
    ),
  );
}

class LexeDesignPage extends StatefulWidget {
  const LexeDesignPage({
    super.key,
    required this.config,
    required this.uriEvents,
  });

  final Config config;
  final UriEvents uriEvents;

  @override
  State<LexeDesignPage> createState() => _LexeDesignPageState();
}

class _LexeDesignPageState extends State<LexeDesignPage> {
  // When this stream ticks, all the payments' createdAt label should update.
  // This stream ticks every 30 seconds.
  final DateTimeNotifier paymentDateUpdates = DateTimeNotifier(
    period: const Duration(seconds: 30),
  );

  @override
  void dispose() {
    this.paymentDateUpdates.dispose();
    super.dispose();
  }

  ValueListenable<FiatRate?> makeFiatRateStream() =>
      Stream.fromIterable(<FiatRate?>[
            const FiatRate(fiat: "USD", rate: 97111.19),
            const FiatRate(fiat: "USD", rate: 97222.29),
            const FiatRate(fiat: "USD", rate: 97333.39),
          ])
          .interval(const Duration(seconds: 2))
          .shareValueSeeded(null)
          .streamValueNotifier();

  /// Complete the payment after a few seconds
  ValueNotifier<Payment> makeCompletingPayment(final Payment payment) {
    final notifier = ValueNotifier(payment);

    unawaited(
      Future.delayed(const Duration(seconds: 4), () {
        final p = notifier.value;

        // For inbound LN invoice payments, simulate the transition from
        // pending (showing invoice amount) to completed (showing received
        // amount after receiver fees).
        final int? completedAmountSats;
        final int completedFeesSats;
        if (p.kind is PaymentKind_Invoice &&
            p.direction == PaymentDirection.inbound &&
            p.invoice?.amountSats != null) {
          final invoiceAmount = p.invoice!.amountSats!;
          // Simulate 0.5% receiver fee
          completedFeesSats = (invoiceAmount * 0.005).round();
          completedAmountSats = invoiceAmount - completedFeesSats;
        } else {
          completedAmountSats = p.amountSats;
          completedFeesSats = p.feesSats;
        }

        final finalizedAt = DateTime.now().millisecondsSinceEpoch;
        notifier.value = p.copyWith(
          amountSats: completedAmountSats,
          feesSats: completedFeesSats,
          status: PaymentStatus.completed,
          statusStr: "completed",
          updatedAt: finalizedAt,
          finalizedAt: finalizedAt,
        );
      }),
    );

    return notifier;
  }

  /// Build the list of design mode components.
  /// Public for `integration_test/design_screenshots_test.dart`.
  List<Component> buildComponentsList(BuildContext context) {
    final mockApp = mocks.MockAppHandle(
      balance: mocks.balanceDefault,
      payments: mocks.defaultDummyPayments,
      channels: mocks.defaultDummyChannels,
    );
    final mockAppErr = mocks.MockAppHandleErr(
      balance: mocks.balanceDefault,
      payments: mocks.defaultDummyPayments,
      channels: mocks.defaultDummyChannels,
    );
    final mockSignupApi = mocks.MockSignupApi(app: mockApp);
    const mockSignupApiErr = mocks.MockSignupApiErr();
    final mockRestoreApi = mocks.MockRestoreApi(app: mockApp);
    const mockRestoreApiErr = mocks.MockRestoreApiErr();
    const mockRootSeed = MockRootSeed();
    const mockRootSeedStore = mocks.MockRootSeedStore(rootSeed: mockRootSeed);
    final mockSignupCtx = SignupCtx(
      this.widget.config,
      mockRootSeed,
      GDriveAuth.mock,
      mockSignupApi,
    );
    final mockSignupCtxErr = SignupCtx(
      this.widget.config,
      mockRootSeed,
      GDriveAuth.mockError,
      mockSignupApiErr,
    );

    final clientPaymentIdBytes = List.generate(32, (idx) => idx);
    final clientPaymentId = ClientPaymentId(
      id: U8Array32(Uint8List.fromList(clientPaymentIdBytes)),
    );

    final mockFiatRates = ValueNotifier<FiatRates?>(FiatRates.dummy());
    final mockFiatRate = ValueNotifier<FiatRate?>(
      mockFiatRates.value!.findByFiat("USD"),
    );

    final mockUriFlowCtx = NeedUriState(
      app: mockApp,
      configNetwork: this.widget.config.network,
      balance: mockApp.balance,
      clientPaymentId: clientPaymentId,
      fiatRate: mockFiatRate,
      fiatRates: mockFiatRates,
    );

    const feeEstimates = PayOnchainPreflightResponse(
      high: FeeEstimate(amountSats: 849),
      normal: FeeEstimate(amountSats: 722),
      background: FeeEstimate(amountSats: 563),
    );

    return [
      Component(
        "LandingPage",
        (context) => LandingPage(
          config: this.widget.config,
          rootSeed: mockRootSeed,
          gdriveAuth: GDriveAuth.mock,
          signupApi: mockSignupApi,
          restoreApi: mockRestoreApi,
          uriEvents: this.widget.uriEvents,
          fixedShaderTime: null,
        ),
      ),
      Component(
        "AppLoadErrorPage",
        (context) => const AppLoadErrorPage(
          errorMessage:
              "Failed to load app: Error starting node: Something wrong happened",
        ),
      ),
      Component(
        "SignupPage (mock gdrive)",
        (context) => SignupPage(ctx: mockSignupCtx),
        sublist: [
          Component(
            "SignupPage (mock gdrive error)",
            (context) => SignupPage(ctx: mockSignupCtxErr),
          ),
          Component(
            "SignupPage (real gdrive)",
            (context) => SignupPage(
              ctx: SignupCtx(
                this.widget.config,
                mockRootSeed,
                GDriveAuth.prod,
                mockSignupApi,
              ),
            ),
          ),
        ],
      ),
      Component(
        "SignupBackupPasswordPage",
        (context) => SignupBackupPasswordPage(
          ctx: mockSignupCtx,
          authInfo: const GDriveServerAuthCode(serverAuthCode: "fake"),
        ),
        sublist: [
          Component(
            "SignupBackupPasswordPage",
            subtitle: "signup error",
            (context) => SignupBackupPasswordPage(
              ctx: mockSignupCtxErr,
              authInfo: const GDriveServerAuthCode(serverAuthCode: "fake"),
            ),
          ),
        ],
      ),
      Component(
        "SignupBackupSeedConfirmPage",
        (context) => SignupBackupSeedConfirmPage(ctx: mockSignupCtx),
      ),
      Component(
        "SignupBackupSeedPage",
        (context) => SignupBackupSeedPage(ctx: mockSignupCtx),
        sublist: [
          Component(
            "SignupBackupSeedPage",
            subtitle: "signup error",
            (context) => SignupBackupSeedPage(ctx: mockSignupCtxErr),
          ),
          Component(
            "SignupBackupSeedPage",
            subtitle: "random",
            (context) => SignupBackupSeedPage(
              ctx: SignupCtx(
                this.widget.config,
                RootSeed.generate(),
                GDriveAuth.mock,
                mockSignupApi,
              ),
            ),
          ),
        ],
      ),
      Component(
        "RestorePage entrypoint (mock gdrive)",
        (context) => RestorePage(
          config: this.widget.config,
          gdriveAuth: GDriveAuth.mock,
          restoreApi: mockRestoreApi,
        ),
      ),
      Component(
        "RestoreGDrivePage (mock gdrive)",
        (context) => RestoreGDriveAuthPage(
          config: this.widget.config,
          gdriveAuth: GDriveAuth.mock,
          restoreApi: mockRestoreApi,
        ),
        sublist: [
          Component(
            "RestoreGDrivePage (real gdrive)",
            (context) => RestoreGDriveAuthPage(
              config: this.widget.config,
              gdriveAuth: GDriveAuth.prod,
              restoreApi: mockRestoreApi,
            ),
          ),
        ],
      ),
      Component(
        "RestoreChooseWalletPage",
        (context) => RestoreChooseWalletPage(
          candidates: const [
            MockGDriveRestoreCandidate(
              userPk:
                  "4072836db6c62f1fd07281feb1f2d6d1b8f05f8be3f0019a9205edff244017f1",
            ),
            MockGDriveRestoreCandidate(
              userPk:
                  "ef64652cc9fc1d79d174bb52d0ffb7ad365db842e72e056aa5c4bfe00bcb20da",
            ),
          ],
          serverAuthCode: const GDriveServerAuthCode(serverAuthCode: "fake"),
          config: this.widget.config,
          restoreApi: mockRestoreApi,
        ),
      ),
      Component(
        "RestorePasswordPage",
        (context) => RestorePasswordPage(
          candidate: const MockGDriveRestoreCandidate(
            userPk:
                "ef64652cc9fc1d79d174bb52d0ffb7ad365db842e72e056aa5c4bfe00bcb20da",
          ),
          serverAuthCode: const GDriveServerAuthCode(serverAuthCode: "fake"),
          config: this.widget.config,
          restoreApi: mockRestoreApi,
        ),
      ),
      Component(
        "RestoreSeedPhrasePage",
        (context) => RestoreSeedPhrasePage(
          config: this.widget.config,
          restoreApi: mockRestoreApi,
        ),
        sublist: [
          Component(
            "RestoreSeedPhrasePage (Error)",
            (context) => RestoreSeedPhrasePage(
              config: this.widget.config,
              restoreApi: mockRestoreApiErr,
            ),
          ),
        ],
      ),
      Component(
        "Initial Deposit",
        (context) => InitialDepositPage(
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
        ),
        sublist: [
          Component(
            "Initial Deposit",
            subtitle: "lightning only",
            (context) => InitialDepositPage(
              lightningOnly: true,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
            ),
          ),
        ],
      ),
      Component(
        "InitialDepositSuccessPage",
        subtitle: "small amount",
        (context) =>
            InitialDepositSuccessPage(amountSats: 1234, fiatRate: mockFiatRate),
        sublist: [
          Component(
            "InitialDepositSuccessPage",
            subtitle: "large amount",
            (context) => InitialDepositSuccessPage(
              amountSats: 12345678,
              fiatRate: mockFiatRate,
            ),
          ),
        ],
      ),
      Component(
        "WalletPage",
        (_) => WalletPage(
          config: this.widget.config,
          app: mockApp,
          settings: LxSettings(mockApp.settingsDb()),
          appData: LxAppData(mockApp.appDataDb()),
          featureFlags: const FeatureFlags.all(),
          uriEvents: this.widget.uriEvents,
          gdriveAuth: GDriveAuth.mock,
        ),
        sublist: [
          Component("WalletPage", subtitle: "fiat rates change every 6s", (_) {
            // The page starts its own FiatRateService, so reach it through
            // the page state and swap its rates every 6s: every fiat
            // amount on the page then updates in place.
            final key = GlobalKey<WalletPageState>();
            final full = FiatRates.dummy();
            // The alternate table keeps EUR, USD and CAD plus the first five,
            // with every rate 1.1x, so both the list and the amounts change.
            final keptCodes = {
              "EUR",
              "USD",
              "CAD",
              ...full.rates.take(5).map((rate) => rate.fiat),
            };
            final limited = FiatRates(
              timestampMs: full.timestampMs,
              rates: [
                for (final rate in full.rates)
                  if (keptCodes.contains(rate.fiat))
                    FiatRate(fiat: rate.fiat, rate: rate.rate * 1.1),
              ],
            );
            var swapped = false;
            Timer.periodic(const Duration(seconds: 6), (_) {
              final service = key.currentState?.fiatRateService;
              if (service == null) return;
              swapped = !swapped;
              service.fiatRates.value = swapped ? limited : full;
            });
            return WalletPage(
              key: key,
              config: this.widget.config,
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            );
          }),
          Component(
            "WalletPage",
            subtitle: "fresh wallet with no payments",
            (_) => WalletPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                payments: [],
                channels: [],
                balance: mocks.balanceZero,
              ),
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            ),
          ),
          Component(
            "WalletPage",
            subtitle: "on-chain-only wallet (80k sats)",
            (_) => WalletPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                payments: [mocks.dummyOnchainInboundCompleted01],
                channels: [],
                balance: mocks.balanceOnchainOnly,
              ),
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            ),
          ),
          Component("WalletPage", subtitle: "banner: nonFunded (no payments)", (
            _,
          ) {
            final app = mocks.MockAppHandle(
              payments: [],
              channels: [],
              balance: mocks.balanceZero,
              walletFundingState: WalletFundingState.nonFunded,
            );
            return WalletPage(
              config: this.widget.config,
              app: app,
              settings: LxSettings(app.settingsDb()),
              appData: LxAppData(app.appDataDb()),
              featureFlags: const FeatureFlags.all(showWalletBanners: true),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            );
          }),
          Component("WalletPage", subtitle: "banner: onChainDeposited", (_) {
            final app = mocks.MockAppHandle(
              payments: [mocks.dummyOnchainInboundCompleted01],
              channels: [],
              balance: mocks.balanceOnchainOnly,
              walletFundingState: WalletFundingState.onChainDeposited,
            );
            return WalletPage(
              config: this.widget.config,
              app: app,
              settings: LxSettings(app.settingsDb()),
              appData: LxAppData(app.appDataDb()),
              featureFlags: const FeatureFlags.all(showWalletBanners: true),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            );
          }),
          Component("WalletPage", subtitle: "banner: channelOpening", (_) {
            final app = mocks.MockAppHandle(
              payments: [mocks.dummyOnchainInboundCompleted01],
              channels: [],
              balance: mocks.balanceOnchainOnly,
              walletFundingState: WalletFundingState.channelOpening,
            );
            return WalletPage(
              config: this.widget.config,
              app: app,
              settings: LxSettings(app.settingsDb()),
              appData: LxAppData(app.appDataDb()),
              featureFlags: const FeatureFlags.all(showWalletBanners: true),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            );
          }),
          Component("WalletPage", subtitle: "banner: channelReserveNotMet", (
            _,
          ) {
            final app = mocks.MockAppHandle(
              payments: [mocks.dummyInvoiceInboundCompleted03],
              channels: [mocks.dummyChannelLightningOnly],
              balance: mocks.balanceLightningOnly,
              walletFundingState: WalletFundingState.channelReserveNotMet,
            );
            return WalletPage(
              config: this.widget.config,
              app: app,
              settings: LxSettings(app.settingsDb()),
              appData: LxAppData(app.appDataDb()),
              featureFlags: const FeatureFlags.all(showWalletBanners: true),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            );
          }),
        ],
      ),

      Component(
        "EditHumanBitcoinAddressPage",
        (context) => MultistepFlow<String?>(
          builder: (_) => EditHumanBitcoinAddressPage(
            humanBitcoinAddressService: HumanBitcoinAddressService(
              app: mockApp,
              appData: LxAppData(mockApp.appDataDb()),
            ),
            balanceState: ValueNotifier(BalanceState.placeholder),
          ),
        ),
      ),
      Component(
        "NeedUriPage",
        subtitle: "expect pay flow",
        (context) => NeedUriPage(
          startNewFlow: true,
          uriFlowCtx: mockUriFlowCtx,
          expectClaimFlow: false,
        ),
        sublist: [
          Component(
            "NeedUriPage",
            subtitle: "expect claim flow",
            (context) => NeedUriPage(
              startNewFlow: true,
              uriFlowCtx: mockUriFlowCtx,
              expectClaimFlow: true,
            ),
          ),
        ],
      ),
      Component(
        "OpenUriPage",
        subtitle: "lexeconnect",
        (context) => OpenUriPage(
          app: mockApp,
          best: mockUriFlowCtx.resolve("https://lexe.app/connect"),
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
          uriFlowCtx: Future.value(Ok(mockUriFlowCtx)),
        ),
        sublist: [
          Component(
            "OpenUriPage",
            subtitle: "lnurl-auth",
            (context) => OpenUriPage(
              app: mockApp,
              best: mockUriFlowCtx.resolve("keyauth://lexe.app"),
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              uriFlowCtx: Future.value(Ok(mockUriFlowCtx)),
            ),
          ),
          Component(
            "OpenUriPage",
            subtitle: "pay flow",
            (context) => OpenUriPage(
              app: mockApp,
              best: mockUriFlowCtx.resolve("lnurl@lexe.app"),
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              uriFlowCtx: Future.value(Ok(mockUriFlowCtx)),
            ),
          ),
          Component(
            "OpenUriPage",
            subtitle: "pay or claim",
            (context) => OpenUriPage(
              app: mockApp,
              best: mockUriFlowCtx.resolve("lnurlw://lexe.app"),
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              uriFlowCtx: Future.value(Ok(mockUriFlowCtx)),
            ),
          ),
          Component(
            "OpenUriPage",
            subtitle: "node timeout",
            (context) => OpenUriPage(
              app: mockApp,
              best: mockUriFlowCtx.resolve("lnurl@lexe.app"),
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              uriFlowCtx: Future.delayed(
                const Duration(seconds: 2),
                () => Err(TimeoutException(null)),
              ),
            ),
          ),
        ],
      ),
      Component(
        "ClaimPaymentAmountPage",
        subtitle: "lnurl-withdraw",
        (context) => ClaimPaymentPage(
          startNewFlow: true,
          claimCtx: ClaimState_NeedAmount(
            app: mockApp,
            fiatRate: mockFiatRate,
            fiatRates: mockFiatRates,
            claimMethod: ClaimMethod_LnurlWithdraw(
              httpUrl:
                  "https://send.laisee.org/withdraw/api/v1/lnurl/5AXKHMxBFNqFseJFFNSTye",
              withdrawRequest: mocks.defaultLnurlWithdrawRequest,
            ),
          ),
        ),
      ),
      Component(
        "ClaimPaymentConfirmPage",
        subtitle: "lnurl-withdraw",
        (context) => ClaimPaymentPage(
          startNewFlow: true,
          claimCtx: ClaimState_NeedConfirm(
            app: mockApp,
            fiatRate: mockFiatRate.value,
            claimable: ClaimReady_LnurlWithdraw(
              httpUrl:
                  "https://send.laisee.really.long.org/withdraw/api/v1/lnurl/5AXKHMxBFNqFseJFFNSTye",
              withdrawRequest: mocks.defaultLnurlWithdrawRequest,
              amountMsat: 7000,
            ),
          ),
        ),
      ),
      Component(
        "SendPaymentAmountPage",
        subtitle: "onchain",
        (context) => SendPaymentPage(
          startNewFlow: true,
          sendCtx: SendState_NeedAmount(
            app: mockApp,
            configNetwork: this.widget.config.network,
            balance: mockApp.balance,
            clientPaymentId: clientPaymentId,
            fiatRate: mockFiatRate,
            fiatRates: mockFiatRates,
            paymentMethod: const PaymentMethod.onchain(
              Onchain(
                address: "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4",
                message:
                    "Rocks, stones, and ancient old thrones; "
                    "petals, blooms, and whispering tunes.",
              ),
            ),
          ),
        ),
        sublist: [
          Component(
            "SendPaymentAmountPage",
            subtitle: "invoice",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate,
                fiatRates: mockFiatRates,
                paymentMethod: const PaymentMethod.invoice(
                  Invoice(
                    string:
                        "lnbcrt1qqp4ydsdq22dhxzcmtwvpp5kv0433rmqrm6rj9r70dv4z5w3vyfdda97lzacf2z2ue06tdrz45ssp54jrpc79t9myqyywfslvr5f94tt938xpxcvm8hzu7hc7275lq9stq9qyysgqcqpcxq9p4yd3l05qyptltyujph97g7t9yw6exnlxce76uk9qcqq7h2hdp28qagh9cc77fn6vhukccvr8hedgmq0y6r84vusrsz3z86d4ty2scldj3eqq3mm4ln",
                    createdAt: 1741232485000,
                    expiresAt: 1741233485000,
                    description:
                        "Snips, snails and puppy-dog tails; "
                        "sugar, spice, and everything nice.",
                    payeePubkey:
                        "28157d6ca3555a0a3275817d0832c535955b28b20a55f9596f6873434feebfd797d4b245397fab8f8f94dcdd32aac475d64893aa042f18b8d725e116082ae909",
                  ),
                ),
              ),
            ),
          ),
          Component(
            "SendPaymentAmountPage",
            subtitle: "offer",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate,
                fiatRates: mockFiatRates,
                paymentMethod: const PaymentMethod.offer(mocks.defaultOffer),
              ),
            ),
          ),
          Component(
            "SendPaymentAmountPage",
            subtitle: "offer with min amount",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate,
                fiatRates: mockFiatRates,
                paymentMethod: PaymentMethod.offer(
                  Offer(
                    string: mocks.defaultOffer.string,
                    description: mocks.defaultOffer.description,
                    expiresAt: mocks.defaultOffer.expiresAt,
                    minAmountSats: 2000,
                    payee: mocks.defaultOffer.payee,
                    payeePubkey: mocks.defaultOffer.payeePubkey,
                  ),
                ),
              ),
            ),
          ),
          Component(
            "SendPaymentAmountPage",
            subtitle: "onchain (preflight error)",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockAppErr,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate,
                fiatRates: mockFiatRates,
                paymentMethod: const PaymentMethod.onchain(
                  Onchain(
                    address: "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4",
                    label:
                        "Sighs, leers, and crocodile tears; "
                        "rings, jings, and other fine things.",
                  ),
                ),
              ),
            ),
          ),
          Component(
            "SendPaymentAmountPage",
            subtitle: "lnurl",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate,
                fiatRates: mockFiatRates,
                paymentMethod: PaymentMethod.lnurlPay(
                  LnurlPay(
                    payRequest: LnurlPayRequest(
                      callback: "https://example.com/pay",
                      commentAllowed: 140,
                      minSendableMsat: 1000,
                      maxSendableMsat: 10000,
                      metadata: LnurlPayRequestMetadata(
                        description: "Donate to philip@lexe.app",
                        longDescription:
                            "here a really long description that should be displayed in the details page might be long enough to wrap around",
                        email: "philip@lexe.app",
                        raw:
                            "lnurl1dp68gurn8ghj7mrww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn5m9hrpazx2ep0un9x5e3v9e0l9ghj7mmww4exctt5dahkccn",
                        descriptionHash: U8Array32.init(),
                      ),
                    ),
                    lnurl: "lnurlp://lexe.app/.well-known/lnurlp/philip",
                  ),
                ),
              ),
            ),
          ),
          Component(
            "SendPaymentAmountPage",
            subtitle: "no fiat rates",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_NeedAmount(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: ValueNotifier(null),
                fiatRates: ValueNotifier(null),
                paymentMethod: const PaymentMethod.onchain(
                  Onchain(
                    address: "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4",
                    message:
                        "Rocks, stones, and ancient old thrones; "
                        "petals, blooms, and whispering tunes.",
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
      Component(
        "SendPaymentConfirmPage",
        subtitle: "onchain",
        (context) => SendPaymentPage(
          startNewFlow: true,
          sendCtx: SendState_Preflighted(
            app: mockApp,
            configNetwork: this.widget.config.network,
            balance: mockApp.balance,
            clientPaymentId: clientPaymentId,
            fiatRate: mockFiatRate.value,
            preflightedPayment: const PreflightedPayment_Onchain(
              onchain: Onchain(
                address: "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4",
                message: "Donation for project xyz",
              ),
              preflight: feeEstimates,
              amountSats: 2500,
            ),
          ),
        ),
        sublist: [
          Component(
            "SendPaymentConfirmPage",
            subtitle: "pay invoice error",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_Preflighted(
                app: mockAppErr,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate.value,
                preflightedPayment: (() {
                  final invoice = mocks.dummyInvoiceOutboundPending01.invoice!;
                  final amountSats = invoice.amountSats!;
                  return PreflightedPayment_Invoice(
                    invoice: invoice,
                    preflight: PayInvoicePreflightResponse(
                      amountSats: amountSats,
                      feesSats: (0.0095 * amountSats).truncate(),
                      ldkRoute: Uint8List(0),
                    ),
                    amountSats: amountSats,
                    message: "You grind my beans just right",
                  );
                })(),
              ),
            ),
          ),
        ],
      ),
      Component(
        "ReceivePaymentPage",
        subtitle: "with peek hint animation",
        (context) => ReceivePaymentPage(
          app: mockApp,
          appData: LxAppData(mockApp.appDataDb()),
          featureFlags: const FeatureFlags.all(),
          provisionService: ProvisionService(app: mockApp),
          fiatRate: this.makeFiatRateStream(),
          fiatRates: mockFiatRates,
          settings: LxSettings(mockApp.settingsDb()),
          uriFlowCtx: mockUriFlowCtx,
        ),
        sublist: [
          Component(
            "ReceivePaymentPage",
            subtitle: "hint already seen",
            (context) => ReceivePaymentPage(
              app: mockApp,
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              provisionService: ProvisionService(app: mockApp),
              fiatRate: this.makeFiatRateStream(),
              fiatRates: mockFiatRates,
              settings: LxSettings(mocks.MockSettingsDbWithSeenHint()),
              uriFlowCtx: mockUriFlowCtx,
            ),
          ),
          Component(
            "ReceivePaymentPage",
            subtitle: "fetch invoice error",
            (context) => ReceivePaymentPage(
              app: mockAppErr,
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              provisionService: ProvisionService(app: mockApp),
              fiatRate: this.makeFiatRateStream(),
              fiatRates: mockFiatRates,
              settings: LxSettings(mocks.MockSettingsDbWithSeenHint()),
              uriFlowCtx: mockUriFlowCtx,
            ),
          ),
        ],
      ),
      Component(
        "ReceiveInvoicePaymentEditPage",
        (context) => ReceiveInvoicePaymentEditPage(
          prev: const AmountDescription(amountSats: null, description: null),
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
        ),
      ),
      Component(
        "ReceiveOfferPaymentEditPage",
        (context) => ReceiveOfferPaymentEditPage(
          prev: const AmountDescription(amountSats: null, description: null),
        ),
      ),
      Component(
        "BuyPage",
        (context) => BuyPage(
          app: mockApp,
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
        ),
      ),
      Component(
        "PaymentDetailPage",
        subtitle: "Onchain outbound (failed)",
        (context) => PaymentDetailPageInner(
          app: mockApp,
          settings: LxSettings(mockApp.settingsDb()),
          payment: ValueNotifier(mocks.dummyOnchainOutboundFailed01),
          paymentDateUpdates: this.paymentDateUpdates,
          fiatRate: this.makeFiatRateStream(),
          isSyncing: ValueNotifier(false),
          triggerRefresh: () {},
        ),
        sublist: [
          Component(
            "PaymentDetailPage",
            subtitle: "Onchain inbound (completed)",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(mocks.dummyOnchainInboundCompleted01),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
          Component(
            "PaymentDetailPage",
            subtitle: "LN invoice inbound (pending -> complete)",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: this.makeCompletingPayment(
                mocks.dummyLnInvoiceInboundPendingToComplete,
              ),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
          Component(
            "PaymentDetailPage",
            subtitle: "LN invoice inbound (pending, cancelable)",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(
                mocks.dummyLnInvoiceInboundPendingToComplete,
              ),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
          Component(
            "PaymentDetailPage",
            subtitle: "LN offer outbound (completed)",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(mocks.dummyOfferOutboundPayment01),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
          Component(
            "PaymentDetailPage",
            subtitle: "LN offer inbound (completed)",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(mocks.dummyOfferInboundPayment01),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
          Component(
            "PaymentDetailPage",
            subtitle: "Waived channel fee",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(mocks.dummyWaivedChannelFee01),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
          ),
        ],
      ),
      Component("ChannelsPage", (context) {
        // TODO(phlip9): fix issue where fiat rate unsets after hot reload
        final nodeInfoService = NodeInfoService(app: mockApp);
        final fiatRate = this.makeFiatRateStream();
        final balanceState = combine2(
          nodeInfoService.nodeInfo,
          fiatRate,
          (nodeInfo, fiatRate) =>
              BalanceState(balanceSats: nodeInfo?.balance, fiatRate: fiatRate),
        );
        return ChannelsPage(
          app: mockApp,
          fiatRate: fiatRate,
          fiatRates: mockFiatRates,
          nodeInfoService: nodeInfoService,
          balanceState: balanceState,
        );
      }),
      Component(
        "OpenChannelPage",
        (context) => OpenChannelPage(
          app: mockApp,
          balanceState: ValueNotifier(
            const BalanceState(
              balanceSats: mocks.balanceOnchainOnly,
              fiatRate: FiatRate(fiat: "USD", rate: 73111.19),
            ),
          ),
          fiatRates: mockFiatRates,
        ),
        sublist: [
          Component(
            "OpenChannelPage",
            subtitle: "preflight error",
            (context) => OpenChannelPage(
              app: mockAppErr,
              balanceState: ValueNotifier(
                const BalanceState(
                  balanceSats: mocks.balanceOnchainOnly,
                  fiatRate: FiatRate(fiat: "USD", rate: 73111.19),
                ),
              ),
              fiatRates: mockFiatRates,
            ),
          ),
        ],
      ),
      Component(
        "OpenChannelConfirmPage",
        (context) => OpenChannelConfirmPage(
          app: mockApp,
          fiatRate: const FiatRate(fiat: "USD", rate: 73111.19),
          channelValueSats: 6500,
          userChannelId: UserChannelId(id: U8Array16.init()),
          preflight: const OpenChannelPreflightResponse(feeEstimateSats: 122),
        ),
        sublist: [
          Component(
            "OpenChannelConfirmPage",
            subtitle: "error",
            (context) => OpenChannelConfirmPage(
              app: mockAppErr,
              fiatRate: const FiatRate(fiat: "USD", rate: 73111.19),
              channelValueSats: 6500,
              userChannelId: UserChannelId(id: U8Array16.init()),
              preflight: const OpenChannelPreflightResponse(
                feeEstimateSats: 122,
              ),
            ),
          ),
        ],
      ),
      Component(
        "CloseChannelPage",
        (context) => CloseChannelPage(
          app: mockApp,
          fiatRate: this.makeFiatRateStream(),
          channels: ValueNotifier(
            ChannelsList.fromApi(
              ListChannelsResponse(channels: mockApp.channels),
            ),
          ),
        ),
        sublist: [
          Component(
            "CloseChannelPage",
            subtitle: "preflight error",
            (context) => CloseChannelPage(
              app: mockAppErr,
              fiatRate: this.makeFiatRateStream(),
              channels: ValueNotifier(
                ChannelsList.fromApi(
                  ListChannelsResponse(channels: mockApp.channels),
                ),
              ),
            ),
          ),
        ],
      ),
      Component(
        "CloseChannelConfirmPage",
        (context) => CloseChannelConfirmPage(
          app: mockApp,
          fiatRate: this.makeFiatRateStream(),
          channelId:
              "2607641588c8a779a6f7e7e2d110b0c67bc1f01b9bb9a89bbe98c144f0f4b04c",
          channelOurBalanceSats: 300231,
          preflight: const CloseChannelPreflightResponse(feeEstimateSats: 1100),
        ),
        sublist: [
          Component(
            "CloseChannelConfirmPage",
            subtitle: "error",
            (context) => CloseChannelConfirmPage(
              app: mockAppErr,
              fiatRate: this.makeFiatRateStream(),
              channelId:
                  "2607641588c8a779a6f7e7e2d110b0c67bc1f01b9bb9a89bbe98c144f0f4b04c",
              channelOurBalanceSats: 300231,
              preflight: const CloseChannelPreflightResponse(
                feeEstimateSats: 1100,
              ),
            ),
          ),
        ],
      ),
      Component(
        "ScanPage",
        (_) => MultistepFlow<SendFlowResult>(
          builder: (_) => ScanPage(uriFlowCtx: mockUriFlowCtx),
        ),
      ),
      Component("NodeInfoPage", (_) {
        final nodeInfo = ValueNotifier<NodeInfo?>(null);
        const userInfo = AppUserInfo(
          userPk:
              "52b999003525a3d905f9916eff26cee6625a3976fc25270ce5b3e79aa3c16f45",
          nodePk:
              "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b",
          nodePkProof:
              "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b46304402206f762d23d206f3af2ffa452a71a11bca3df68838408851ab77931d7eb7fa1ef6022057141408428d6885d00ca6ca50e6d702aeab227c1550135be5fce4af4e726736",
        );
        unawaited(
          Future.delayed(const Duration(seconds: 1), () {
            nodeInfo.value = NodeInfo(
              nodePk: userInfo.nodePk,
              version: "1.2.3",
              measurement:
                  "1d97c2c837b09ec7b0e0b26cb6fa9a211be84c8fdb53299cc9ee8884c7a25ac1",
              balance: mocks.balanceZero,
            );
          }),
        );
        return NodeInfoPage(
          nodeInfo: nodeInfo,
          userInfo: userInfo,
          app: mockApp,
        );
      }),
      Component(
        "OnchainDescriptorsPage",
        (_) => OnchainDescriptorsPage(app: mockApp),
        sublist: [
          Component(
            "OnchainDescriptorsPage",
            subtitle: "error",
            (_) => OnchainDescriptorsPage(app: mockAppErr),
          ),
        ],
      ),
      Component(
        "SecurityPage",
        subtitle: "gdrive connected",
        (_) => SecurityPage(
          config: this.widget.config,
          app: mockApp,
          gdriveAuth: GDriveAuth.mock,
          rootSeedStore: mockRootSeedStore,
        ),
        sublist: [
          Component(
            "SecurityPage",
            subtitle: "gdrive not connected",
            (_) => SecurityPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                balance: mocks.balanceDefault,
                payments: mocks.defaultDummyPayments,
                channels: mocks.defaultDummyChannels,
                gDriveStatus: const GDriveStatus.disabled(),
              ),
              gdriveAuth: GDriveAuth.mock,
              rootSeedStore: mockRootSeedStore,
            ),
          ),
          Component(
            "SecurityPage",
            subtitle: "gdrive error",
            (_) => SecurityPage(
              config: this.widget.config,
              app: mockAppErr,
              gdriveAuth: GDriveAuth.mock,
              rootSeedStore: mockRootSeedStore,
            ),
          ),
          Component(
            "SecurityPage",
            subtitle: "gdrive not connected, real gdrive",
            (_) => SecurityPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                balance: mocks.balanceDefault,
                payments: mocks.defaultDummyPayments,
                channels: mocks.defaultDummyChannels,
                gDriveStatus: const GDriveStatus.disabled(),
              ),
              gdriveAuth: GDriveAuth.prod,
              rootSeedStore: mockRootSeedStore,
            ),
          ),
        ],
      ),
      Component(
        "SettingsPage",
        (_) {
          final appData = LxAppData(mockApp.appDataDb());
          return SettingsPage(
            fiatRateService: FiatRateService.start(
              app: mockApp,
              appData: appData,
            ),
            network: this.widget.config.network,
            userSettingsService: UserSettingsService(
              app: mockApp,
              appData: appData,
            ),
          );
        },
        sublist: [
          Component("SettingsPage", subtitle: "fetch error", (_) {
            final appData = LxAppData(mockAppErr.appDataDb());
            return SettingsPage(
              fiatRateService: FiatRateService.start(
                app: mockAppErr,
                appData: appData,
              ),
              network: this.widget.config.network,
              userSettingsService: UserSettingsService(
                app: mockAppErr,
                appData: appData,
              ),
            );
          }),
          Component("FiatCurrencyPage", (_) {
            final appData = LxAppData(mockApp.appDataDb());
            return FiatCurrencyPage(
              fiatRateService: FiatRateService.start(
                app: mockApp,
                appData: appData,
              ),
              userSettingsService: UserSettingsService(
                app: mockApp,
                appData: appData,
              ),
            );
          }),
          Component(
            "AutoWithdrawPage",
            subtitle: "on",
            (_) => AutoWithdrawPage(
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              network: this.widget.config.network,
              unpauseOnSave: false,
              settings: mocks.userSettingsAutoWithdraw,
              userSettingsService: UserSettingsService(
                app: mockApp,
                appData: LxAppData(mockApp.appDataDb()),
              ),
            ),
          ),
        ],
      ),
      Component(
        "ChangeBackupPasswordPage (mock gdrive)",
        (context) => ChangeBackupPasswordPage(
          config: this.widget.config,
          gdriveAuth: GDriveAuth.mock,
          rootSeedStore: mockRootSeedStore,
        ),
        sublist: [
          Component(
            "ChangeBackupPasswordPage (mock gdrive error)",
            (context) => ChangeBackupPasswordPage(
              config: this.widget.config,
              gdriveAuth: GDriveAuth.mockError,
              rootSeedStore: mockRootSeedStore,
            ),
          ),
          Component(
            "ChangeBackupPasswordPage (real gdrive)",
            (context) => ChangeBackupPasswordPage(
              config: this.widget.config,
              gdriveAuth: GDriveAuth.prod,
              rootSeedStore: mockRootSeedStore,
            ),
          ),
        ],
      ),
      Component("SeedPhrasePage", (_) {
        return const SeedPhrasePage(seedPhrase: mocks.seedWords1);
      }),
      Component(
        "SdkClientsPage",
        (_) => ClientsPage(
          app: mockApp,
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
          network: this.widget.config.network,
        ),
        sublist: [
          Component(
            "SdkClientsPage",
            subtitle: "error",
            (_) => ClientsPage(
              app: mockAppErr,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              network: this.widget.config.network,
            ),
          ),
        ],
      ),
      Component(
        "SdkCreateClientPage",
        (_) => CreateClientPage(
          app: mockApp,
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
        ),
      ),
      Component(
        "SdkCreateClientScopesPage",
        (_) => CreateClientScopesPage(
          app: mockApp,
          flow: CreateClientFlow(
            fiatRate: mockFiatRate,
            fiatRates: mockFiatRates,
          ),
        ),
      ),
      Component(
        "SdkCreateClientBudgetPage",
        (_) => CreateClientBudgetPage(
          app: mockApp,
          flow: CreateClientFlow(
            fiatRate: mockFiatRate,
            fiatRates: mockFiatRates,
          )..scopePicker.selectRole(ClientRole.spender),
        ),
        sublist: [
          Component(
            "SdkCreateClientBudgetPage",
            subtitle: "every 2 weeks",
            (_) => CreateClientBudgetPage(
              app: mockApp,
              flow:
                  CreateClientFlow(
                      fiatRate: mockFiatRate,
                      fiatRates: mockFiatRates,
                    )
                    ..scopePicker.selectRole(ClientRole.spender)
                    ..budgetEditor.limit.value = const BitcoinOrFiat.bitcoin(
                      amountMsats: 20000000,
                    )
                    ..budgetEditor.resets.value = true
                    ..budgetEditor.reset.value = const BudgetReset(
                      interval: BudgetResetInterval.weekly,
                      intervalCount: 2,
                    ),
            ),
          ),
          Component(
            "SdkCreateClientBudgetPage",
            subtitle: "fiat limit",
            (_) => CreateClientBudgetPage(
              app: mockApp,
              flow:
                  CreateClientFlow(
                      fiatRate: mockFiatRate,
                      fiatRates: mockFiatRates,
                    )
                    ..scopePicker.selectRole(ClientRole.spender)
                    ..budgetEditor.limit.value = const BitcoinOrFiat.fiat(
                      amount: "20.00",
                      currency: "USD",
                    )
                    ..budgetEditor.resets.value = true
                    ..budgetEditor.reset.value = const BudgetReset(
                      interval: BudgetResetInterval.monthly,
                      intervalCount: 1,
                    ),
            ),
          ),
          Component(
            "SdkCreateClientBudgetPage",
            subtitle: "without limit",
            (_) => CreateClientBudgetPage(
              app: mockApp,
              flow:
                  CreateClientFlow(
                      fiatRate: mockFiatRate,
                      fiatRates: mockFiatRates,
                    )
                    ..scopePicker.selectRole(ClientRole.spender)
                    ..budgetEditor.limited.value = false,
            ),
          ),
        ],
      ),
      Component(
        "SdkCreateClientSummaryPage",
        (_) => CreateClientSummaryPage(
          app: mockApp,
          flow:
              CreateClientFlow(fiatRate: mockFiatRate, fiatRates: mockFiatRates)
                ..labelController.text = "my-server"
                ..scopePicker.selectRole(ClientRole.spender)
                ..budgetEditor.limit.value = const BitcoinOrFiat.bitcoin(
                  amountMsats: 20000000,
                )
                ..budgetEditor.resets.value = true
                ..budgetEditor.reset.value = const BudgetReset(
                  interval: BudgetResetInterval.monthly,
                  intervalCount: 1,
                ),
        ),
      ),
      Component(
        "LexeConnectPage",
        subtitle: "branded, can spend",
        (_) => LexeConnectPage(
          app: mockApp,
          fiatRate: mockFiatRate,
          fiatRates: mockFiatRates,
          request: mocks.zapriteCredentialRequest,
        ),
        sublist: [
          Component(
            "LexeConnectPage",
            subtitle: "verified, can spend",
            (_) => LexeConnectPage(
              app: mockApp,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: mocks.defaultCredentialRequest,
            ),
          ),
          Component(
            "LexeConnectPage",
            subtitle: "verified, weekly budget, no expiration",
            (_) => LexeConnectPage(
              app: mockApp,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: const CredentialRequest(
                connectionString: "https://lexe.app/connect",
                requester: RequesterDisplay.verified(
                  domain: "billsplit.com",
                  branding: null,
                ),
                account: "@janedoe",
                scopes: ["read_info", "receive", "spend"],
                permissions: [],
                canSpend: true,
                budget: Budget(
                  limit: BitcoinOrFiat.bitcoin(amountMsats: 50000000),
                  reset: BudgetReset(
                    interval: BudgetResetInterval.weekly,
                    intervalCount: 1,
                  ),
                ),
                label: null,
                expiresAt: null,
              ),
            ),
          ),
          Component(
            "LexeConnectPage",
            subtitle: "unverified (bitcoin-connect:), read-only",
            (_) => LexeConnectPage(
              app: mockApp,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: const CredentialRequest(
                connectionString: "https://lexe.app/connect",
                requester: RequesterDisplay.unverified(
                  schemeHost: "bitcoin-connect:",
                ),
                account: null,
                scopes: ["read"],
                permissions: [],
                canSpend: false,
                budget: null,
                label: null,
                expiresAt: null,
              ),
            ),
          ),
          Component(
            "LexeConnectPage",
            subtitle: "verified, many scopes, API permissions, no label",
            (_) => LexeConnectPage(
              app: mockApp,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: const CredentialRequest(
                connectionString: "https://lexe.app/connect",
                requester: RequesterDisplay.verified(
                  domain: "billsplit.com",
                  branding: null,
                ),
                account: "@janedoe",
                scopes: [
                  "read_info",
                  "read_payments",
                  "read",
                  "receive",
                  "manage_channels",
                  "spend",
                ],
                permissions: ["pay_invoice", "create_invoice", "get_payments"],
                canSpend: true,
                budget: null,
                label: null,
                expiresAt: null,
              ),
            ),
          ),
          Component(
            "LexeConnectPage",
            subtitle: "verified, error on approve",
            (_) => LexeConnectPage(
              app: mockAppErr,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: mocks.defaultCredentialRequest,
            ),
          ),
          Component(
            "LexeConnectPage",
            subtitle: "unverified (mailbox), unrecognized scopes",
            (_) => LexeConnectPage(
              app: mockApp,
              fiatRate: mockFiatRate,
              fiatRates: mockFiatRates,
              request: const CredentialRequest(
                connectionString: "https://lexe.app/connect",
                requester: RequesterDisplay.unverified(schemeHost: null),
                account: "janedoe@gmail.com",
                scopes: ["read_info", "fly", "receive", "swim"],
                permissions: ["create_invoice", "get_payments"],
                canSpend: false,
                budget: null,
                label: "BillSplit App",
                expiresAt: null,
              ),
            ),
          ),
        ],
      ),
      Component(
        "EditBudgetPage",
        subtitle: "fixed monthly reset, sats",
        (_) => EditBudgetPage(
          controller: BudgetEditorController.fromBudget(
            const Budget(
              limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
              reset: BudgetReset(
                interval: BudgetResetInterval.monthly,
                intervalCount: 1,
              ),
            ),
          ),
          fiatRate: mockFiatRate.value,
          fiatRates: mockFiatRates.value,
          fixedCurrency: satsCode,
          resetFixed: true,
        ),
        sublist: [
          Component(
            "EditBudgetPage",
            subtitle: "fixed monthly reset, USD",
            (_) => EditBudgetPage(
              controller: BudgetEditorController.fromBudget(
                const Budget(
                  limit: BitcoinOrFiat.fiat(amount: "20.00", currency: "USD"),
                  reset: BudgetReset(
                    interval: BudgetResetInterval.monthly,
                    intervalCount: 1,
                  ),
                ),
              ),
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              fixedCurrency: "USD",
              resetFixed: true,
            ),
          ),
          Component(
            "EditBudgetPage",
            subtitle: "fixed 12-month reset",
            (_) => EditBudgetPage(
              controller: BudgetEditorController.fromBudget(
                const Budget(
                  limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
                  reset: BudgetReset(
                    interval: BudgetResetInterval.monthly,
                    intervalCount: 12,
                  ),
                ),
              ),
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              fixedCurrency: satsCode,
              resetFixed: true,
            ),
          ),
          Component(
            "EditBudgetPage",
            subtitle: "fixed, never resets",
            (_) => EditBudgetPage(
              controller: BudgetEditorController.fromBudget(
                const Budget(
                  limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
                ),
              ),
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              fixedCurrency: satsCode,
              resetFixed: true,
            ),
          ),
          Component(
            "EditBudgetPage",
            subtitle: "open reset",
            (_) => EditBudgetPage(
              controller: BudgetEditorController.fromBudget(
                const Budget(
                  limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
                  reset: BudgetReset(
                    interval: BudgetResetInterval.weekly,
                    intervalCount: 2,
                  ),
                ),
              ),
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              fixedCurrency: satsCode,
              resetFixed: false,
            ),
          ),
          Component(
            "EditBudgetPage",
            subtitle: "no budget",
            (_) => EditBudgetPage(
              controller: BudgetEditorController.fromBudget(null),
              fiatRate: mockFiatRate.value,
              fiatRates: mockFiatRates.value,
              fixedCurrency: null,
              resetFixed: false,
            ),
          ),
        ],
      ),
      Component(
        "LnurlAuthPage",
        subtitle: "login",
        (_) =>
            LnurlAuthPage(app: mockApp, request: mocks.defaultLnurlAuthRequest),
        sublist: [
          for (final action in [
            LnurlAuthAction.register,
            LnurlAuthAction.link,
            LnurlAuthAction.auth,
            null,
          ])
            Component(
              "LnurlAuthPage",
              subtitle: action?.name ?? "no action",
              (_) => LnurlAuthPage(
                app: mockApp,
                request: LnurlAuthRequest(
                  url: mocks.defaultLnurlAuthRequest.url,
                  domain: mocks.defaultLnurlAuthRequest.domain,
                  action: action,
                ),
              ),
            ),
          Component(
            "LnurlAuthPage",
            subtitle: "lookalike domain, error on approve",
            (_) => LnurlAuthPage(
              app: mockAppErr,
              request: mocks.lookalikeLnurlAuthRequest,
            ),
          ),
        ],
      ),

      // --- App Store Screenshots ---
      Component(
        "App Store Screenshot 01",
        subtitle: "WalletPage",
        (_) => WalletPage(
          config: this.widget.config,
          app: mocks.MockAppHandleScreenshots(),
          settings: LxSettings(mockApp.settingsDb()),
          appData: LxAppData(mockApp.appDataDb()),
          featureFlags: const FeatureFlags.all(),
          uriEvents: this.widget.uriEvents,
          gdriveAuth: GDriveAuth.mock,
        ),
        sublist: [
          Component(
            "App Store Screenshot 02",
            subtitle: "ReceivePaymentPage (Offer)",
            (_) {
              final mockApp = mocks.MockAppHandleScreenshots();
              return ReceivePaymentPage(
                app: mockApp,
                appData: LxAppData(mockApp.appDataDb()),
                featureFlags: const FeatureFlags.all(),
                provisionService: ProvisionService(app: mockApp),
                fiatRate: ValueNotifier(
                  const FiatRate(fiat: "USD", rate: 96626.76),
                ),
                fiatRates: mockFiatRates,
                settings: LxSettings(mocks.MockSettingsDbWithSeenHint()),
                uriFlowCtx: mockUriFlowCtx,
                designInitialLightningType: PaymentOfferKind.lightningOffer,
              );
            },
          ),
          Component(
            "App Store Screenshot 03",
            subtitle: "SendPaymentConfirmPage (Invoice)",
            (_) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_Preflighted(
                app: mocks.MockAppHandleScreenshots(),
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate.value,
                preflightedPayment: PreflightedPayment_Invoice(
                  invoice: Invoice(
                    string: mocks.dummyInvoiceOutboundPending01.invoice!.string,
                    createdAt: 1686743442000,
                    expiresAt: 1686745442000,
                    payeePubkey: mocks
                        .dummyInvoiceOutboundPending01
                        .invoice!
                        .payeePubkey,
                    amountSats: 10000,
                  ),
                  preflight: PayInvoicePreflightResponse(
                    amountSats: 10000,
                    feesSats: 92,
                    ldkRoute: Uint8List(0),
                  ),
                  amountSats: 10092,
                ),
              ),
            ),
          ),
        ],
      ),

      // --- Docs Screenshots ---
      // Wallet landing page
      Component(
        "DocsLanding01",
        (_) => WalletPage(
          config: this.widget.config,
          app: mocks.MockAppHandleScreenshots(),
          settings: LxSettings(mocks.MockSettingsDb(showSplitBalances: true)),
          appData: LxAppData(mockApp.appDataDb()),
          featureFlags: const FeatureFlags.all(),
          uriEvents: this.widget.uriEvents,
          gdriveAuth: GDriveAuth.mock,
        ),
        screenshot: "docs.lexe.app/landing/01-home.png",
        subtitle: "Home screen",
        sublist: [
          Component(
            "DocsGettingStarted01",
            (context) => LandingPage(
              config: this.widget.config,
              rootSeed: mockRootSeed,
              gdriveAuth: GDriveAuth.mock,
              signupApi: mockSignupApi,
              restoreApi: mockRestoreApi,
              uriEvents: this.widget.uriEvents,
              fixedShaderTime: 8.5,
            ),
            screenshot: "docs.lexe.app/getting-started/01-welcome.png",
            subtitle: "Welcome screen",
          ),
          Component(
            "DocsGettingStarted02",
            (context) => SignupGDriveAuthPage(ctx: mockSignupCtx),
            screenshot: "docs.lexe.app/getting-started/02-google-drive.png",
            subtitle: "Connect Google Drive",
          ),
          Component(
            "DocsGettingStarted03",
            (context) => SignupBackupPasswordPage(
              ctx: mockSignupCtx,
              authInfo: const GDriveServerAuthCode(serverAuthCode: "fake"),
            ),
            screenshot: "docs.lexe.app/getting-started/03-backup-password.png",
            subtitle: "Enter backup password",
          ),
          Component(
            "DocsGettingStarted04",
            (context) => SignupBackupSeedConfirmPage(ctx: mockSignupCtx),
            screenshot:
                "docs.lexe.app/getting-started/04-seed-only-confirm.png",
            subtitle: "Seed phrase-only confirm",
          ),
          Component(
            "DocsGettingStarted05",
            (context) => SignupBackupSeedPage(ctx: mockSignupCtx),
            screenshot: "docs.lexe.app/getting-started/05-seed-phrase.png",
            subtitle: "Backup seed phrase",
          ),
          Component(
            "DocsGettingStarted06",
            (_) => WalletPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                payments: [],
                channels: [],
                balance: mocks.balanceZero,
              ),
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            ),
            screenshot: "docs.lexe.app/getting-started/06-home.png",
            subtitle: "Empty home screen",
          ),
          Component(
            "DocsGettingStarted07",
            (context) => ReceivePaymentPage(
              app: mockApp,
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              provisionService: ProvisionService(app: mockApp),
              fiatRate: this.makeFiatRateStream(),
              fiatRates: mockFiatRates,
              settings: LxSettings(mocks.MockSettingsDbWithSeenHint()),
              uriFlowCtx: mockUriFlowCtx,
            ),
            screenshot:
                "docs.lexe.app/getting-started/07-receive-lightning.png",
            subtitle: "Receive Lightning invoice",
          ),
          Component(
            "DocsGettingStarted08",
            (context) {
              final mockAppLightningOnly = mocks.MockAppHandle(
                balance: mocks.balanceLightningOnly,
                payments: [mocks.dummyInvoiceInboundCompleted03],
                channels: [mocks.dummyChannelLightningOnly],
              );
              final nodeInfoService = NodeInfoService(
                app: mockAppLightningOnly,
              );
              final fiatRate = this.makeFiatRateStream();
              final balanceState = combine2(
                nodeInfoService.nodeInfo,
                fiatRate,
                (nodeInfo, fiatRate) => BalanceState(
                  balanceSats: nodeInfo?.balance,
                  fiatRate: fiatRate,
                ),
              );
              return ChannelsPage(
                app: mockAppLightningOnly,
                fiatRate: fiatRate,
                fiatRates: mockFiatRates,
                nodeInfoService: nodeInfoService,
                balanceState: balanceState,
              );
            },
            screenshot:
                "docs.lexe.app/getting-started/08-channels-after-lightning.png",
            subtitle: "Channels after JIT open",
          ),
          Component(
            "DocsGettingStarted09",
            (context) => ReceivePaymentPage(
              app: mockApp,
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              provisionService: ProvisionService(app: mockApp),
              fiatRate: this.makeFiatRateStream(),
              fiatRates: mockFiatRates,
              settings: LxSettings(mockApp.settingsDb()),
              uriFlowCtx: mockUriFlowCtx,
              designInitialPageIdx: btcPageIdx,
            ),
            screenshot: "docs.lexe.app/getting-started/09-receive-onchain.png",
            subtitle: "Receive Bitcoin address",
          ),
          Component(
            "DocsGettingStarted10",
            (_) => WalletPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                payments: [mocks.dummyOnchainInboundCompleted01],
                channels: [],
                balance: mocks.balanceOnchainOnly,
              ),
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            ),
            screenshot: "docs.lexe.app/getting-started/10-onchain-received.png",
            subtitle: "On-chain funds received",
          ),
          Component(
            "DocsGettingStarted11",
            (context) => OpenChannelPage(
              app: mockApp,
              balanceState: ValueNotifier(
                const BalanceState(
                  balanceSats: mocks.balanceOnchainOnly,
                  fiatRate: FiatRate(fiat: "USD", rate: 94439.00),
                ),
              ),
              fiatRates: mockFiatRates,
              designInitialAmount: 80000,
            ),
            screenshot:
                "docs.lexe.app/getting-started/11-open-channel-amount.png",
            subtitle: "Open channel amount",
          ),
          Component(
            "DocsGettingStarted12",
            (context) => OpenChannelConfirmPage(
              app: mockApp,
              fiatRate: const FiatRate(fiat: "USD", rate: 94439.00),
              channelValueSats: 80000,
              userChannelId: UserChannelId(id: U8Array16.init()),
              preflight: const OpenChannelPreflightResponse(
                feeEstimateSats: 123,
              ),
            ),
            screenshot:
                "docs.lexe.app/getting-started/12-open-channel-confirm.png",
            subtitle: "Confirm channel open",
          ),
          Component(
            "DocsGettingStarted13",
            (context) {
              final mockAppOneChannel = mocks.MockAppHandle(
                balance: mocks.balanceOneChannel,
                payments: [mocks.dummyOnchainInboundCompleted01],
                channels: [mocks.dummyChannelOneChannel],
              );
              final nodeInfoService = NodeInfoService(app: mockAppOneChannel);
              final fiatRate = this.makeFiatRateStream();
              final balanceState = combine2(
                nodeInfoService.nodeInfo,
                fiatRate,
                (nodeInfo, fiatRate) => BalanceState(
                  balanceSats: nodeInfo?.balance,
                  fiatRate: fiatRate,
                ),
              );
              return ChannelsPage(
                app: mockAppOneChannel,
                fiatRate: fiatRate,
                fiatRates: mockFiatRates,
                nodeInfoService: nodeInfoService,
                balanceState: balanceState,
              );
            },
            screenshot:
                "docs.lexe.app/getting-started/13-channels-after-open.png",
            subtitle: "Channel opened",
          ),
          Component(
            "DocsGettingStarted14",
            (_) => WalletPage(
              config: this.widget.config,
              app: mocks.MockAppHandle(
                payments: [mocks.dummyInvoiceInboundCompleted03],
                channels: [mocks.dummyChannelLightningOnly],
                balance: mocks.balanceLightningOnly,
              ),
              settings: LxSettings(mockApp.settingsDb()),
              appData: LxAppData(mockApp.appDataDb()),
              featureFlags: const FeatureFlags.all(),
              uriEvents: this.widget.uriEvents,
              gdriveAuth: GDriveAuth.mock,
            ),
            screenshot: "docs.lexe.app/getting-started/14-home-funded.png",
            subtitle: "Funded wallet (Lightning)",
          ),
          Component(
            "DocsGettingStarted15",
            (context) => NeedUriPage(
              startNewFlow: true,
              uriFlowCtx: mockUriFlowCtx,
              expectClaimFlow: false,
            ),
            screenshot: "docs.lexe.app/getting-started/15-send-who.png",
            subtitle: "Send - Who are we paying?",
          ),
          Component(
            "DocsGettingStarted16",
            (context) => SendPaymentPage(
              startNewFlow: true,
              sendCtx: SendState_Preflighted(
                app: mockApp,
                configNetwork: this.widget.config.network,
                balance: mockApp.balance,
                clientPaymentId: clientPaymentId,
                fiatRate: mockFiatRate.value,
                preflightedPayment: (() {
                  final invoice = mocks.dummyInvoiceOutboundPending01.invoice!;
                  final amountSats = invoice.amountSats!;
                  return PreflightedPayment_Invoice(
                    invoice: invoice,
                    preflight: PayInvoicePreflightResponse(
                      amountSats: amountSats,
                      feesSats: 28,
                      ldkRoute: Uint8List(0),
                    ),
                    amountSats: amountSats,
                  );
                })(),
              ),
            ),
            screenshot: "docs.lexe.app/getting-started/16-send-confirm.png",
            subtitle: "Confirm payment",
          ),
          Component(
            "DocsGettingStarted17",
            (context) => PaymentDetailPageInner(
              app: mockApp,
              settings: LxSettings(mockApp.settingsDb()),
              payment: ValueNotifier(mocks.dummyInvoiceOutboundCompleted02),
              paymentDateUpdates: this.paymentDateUpdates,
              fiatRate: this.makeFiatRateStream(),
              isSyncing: ValueNotifier(false),
              triggerRefresh: () {},
            ),
            screenshot: "docs.lexe.app/getting-started/17-send-success.png",
            subtitle: "Payment sent",
          ),
        ],
      ),

      Component(
        "ShowQrPage",
        subtitle: "standard bip21",
        (_) => const ShowQrPage(
          value:
              "bitcoin:BC1QYLH3U67J673H6Y6ALV70M0PL2YZ53TZHVXGG7U?amount=0.00001&label=sbddesign%3A%20For%20lunch%20Tuesday&message=For%20lunch%20Tuesday",
        ),
        sublist: [
          Component(
            "ShowQrPage",
            subtitle: "bitcoin address only",
            (_) => const ShowQrPage(
              value: "bitcoin:BC1QW508D6QEJXTDG4Y5R3ZARVARY0C5XW7KV8F3T4",
            ),
          ),
          Component(
            "ShowQrPage",
            subtitle: "unified bolt 12",
            (_) => const ShowQrPage(
              value:
                  "bitcoin:BC1QYLH3U67J673H6Y6ALV70M0PL2YZ53TZHVXGG7U?amount=0.00001&label=sbddesign%3A%20For%20lunch%20Tuesday&message=For%20lunch%20Tuesday&lightning=LNBC10U1P3PJ257PP5YZTKWJCZ5FTL5LAXKAV23ZMZEKAW37ZK6KMV80PK4XAEV5QHTZ7QDPDWD3XGER9WD5KWM36YPRX7U3QD36KUCMGYP282ETNV3SHJCQZPGXQYZ5VQSP5USYC4LK9CHSFP53KVCNVQ456GANH60D89REYKDNGSMTJ6YW3NHVQ9QYYSSQJCEWM5CJWZ4A6RFJX77C490YCED6PEMK0UPKXHY89CMM7SCT66K8GNEANWYKZGDRWRFJE69H9U5U0W57RRCSYSAS7GADWMZXC8C6T0SPJAZUP6",
            ),
          ),
        ],
      ),
      Component("Buttons", (_) => const ButtonDesignPage()),
      Component("ModalAsyncFlow", (_) => const ModalAsyncFlowDesignPage()),
      Component("Markdown", (context) => const MarkdownPage()),
      Component("SplitAmountText", (context) => const SplitAmountTextPage()),
      Component(
        "FilledTextPlaceholder",
        (context) => const FilledTextPlaceholderPage(),
      ),
      Component(
        "ChannelBalanceBarRow",
        (context) => const ChannelBalanceBarRowPage(),
      ),
      Component(
        "ErrorMessageSection",
        (context) => const ErrorMessageSectionPage(),
      ),
      Component("SaveFile", (context) => const SaveFilePage()),
      Component("WalletBanner", (context) => const WalletBannerPage()),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final components = this.buildComponentsList(context);

    return Theme(
      data: LxTheme.light(),
      child: Scaffold(
        body: ScrollableSinglePageBody(
          padding: EdgeInsets.zero,
          body: [
            const SizedBox(height: Space.s800),
            const Padding(
              padding: EdgeInsets.symmetric(horizontal: Space.s600),
              child: HeadingText(text: "Lexe Design Home"),
            ),
            const SizedBox(height: Space.s500),
            ...components,
            const SizedBox(height: Space.s800),
          ],
        ),
      ),
    );
  }
}

/// A [Component] with a [Component.sublist] as displayed in the design list.
/// Same as a [ComponentTile] but has a button to reveal its sublist components.
class ComponentGroup extends StatefulWidget {
  const ComponentGroup({super.key, required this.component});

  final Component component;

  @override
  State<ComponentGroup> createState() => _ComponentGroupState();
}

class _ComponentGroupState extends State<ComponentGroup> {
  bool isExpanded = false;

  void onToggle() => this.setState(() => this.isExpanded = !this.isExpanded);

  @override
  Widget build(BuildContext context) {
    final component = this.widget.component;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(child: ComponentTile(component: component)),
            Padding(
              padding: const EdgeInsets.only(right: Space.s400),
              child: AnimatedRotation(
                turns: this.isExpanded ? 0.25 : 0.0,
                duration: const Duration(milliseconds: 150),
                child: IconButton(
                  onPressed: this.onToggle,
                  icon: const Icon(LxIcons.nextSecondary),
                  color: LxColors.fgTertiary,
                ),
              ),
            ),
          ],
        ),

        // Animate the sublist expand/collapse for the ultimate dev view UX hehe
        AnimatedSize(
          duration: const Duration(milliseconds: 150),
          curve: Curves.easeOut,
          alignment: Alignment.topCenter,
          child: this.isExpanded
              ? Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    // Bars around the first & last entry, because otherwise
                    // it's hard to tell sublist sections from main sections
                    for (final (idx, entry) in component.sublist.indexed)
                      DecoratedBox(
                        position: DecorationPosition.foreground,
                        decoration: BoxDecoration(
                          border: Border(
                            top: (idx == 0)
                                ? const BorderSide(
                                    color: LxColors.grey850,
                                    width: 2.0,
                                  )
                                : BorderSide.none,
                            bottom: (idx == component.sublist.length - 1)
                                ? const BorderSide(color: LxColors.grey850)
                                : BorderSide.none,
                          ),
                        ),
                        child: ComponentTile(component: entry, isNested: true),
                      ),
                  ],
                )
              : const SizedBox.shrink(),
        ),
      ],
    );
  }
}

/// A single component as displayed in the design list.
class ComponentTile extends StatelessWidget {
  const ComponentTile({
    super.key,
    required this.component,
    this.isNested = false,
  });

  final Component component;

  final bool isNested;

  @override
  Widget build(BuildContext context) {
    final component = this.component;
    final subtitle = component.subtitle;
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: Space.s600),
      visualDensity: VisualDensity.comfortable,
      dense: true,
      // Sublist entries get a lighter background, to contrast main entries.
      tileColor: this.isNested ? LxColors.grey950 : null,
      title: Text(component.title, style: Fonts.fontUI),
      subtitle: (subtitle != null)
          ? Text(
              subtitle,
              style: Fonts.fontUI.copyWith(
                fontSize: Fonts.size200,
                color: LxColors.fgTertiary,
              ),
            )
          : null,
      onTap: () {
        Navigator.of(
          context,
        ).push(MaterialPageRoute(builder: component.builder));
      },
    );
  }
}

class Component extends StatelessWidget {
  const Component(
    this.title,
    this.builder, {
    super.key,
    this.screenshot,
    this.subtitle,
    this.sublist = const [],
  });

  final String title;
  final WidgetBuilder builder;

  /// Where `just docs-update-screenshots` uploads this page: its key in the
  /// docs R2 bucket, served at `https://docs.iexe.tech/<key>`.
  final String? screenshot;
  final String? subtitle;

  /// Related components, revealed by a disclosure button. Typically other
  /// states of this page, but any grouping works — e.g. the pages this one
  /// leads to.
  final List<Component> sublist;

  @override
  Widget build(BuildContext context) => (this.sublist.isEmpty)
      ? ComponentTile(component: this)
      : ComponentGroup(component: this);
}

// Some design-specific pages

class ButtonDesignPage extends StatelessWidget {
  const ButtonDesignPage({super.key});

  static void onTap() {
    info("tapped");
  }

  @override
  Widget build(BuildContext context) {
    return Theme(
      // // Uncomment to view default material theme:
      // data: ThemeData.light(useMaterial3: true),
      data: LxTheme.light(),
      child: Scaffold(
        appBar: AppBar(
          leadingWidth: Space.appBarLeadingWidth,
          leading: const LxBackButton(isLeading: true),
        ),
        body: ScrollableSinglePageBody(
          body: [
            const HeadingText(text: "Button design page"),
            const SubheadingText(text: "Check button styling here"),
            const SizedBox(height: Space.s600),

            //
            // Outlined Buttons
            //
            const HeadingText(text: "Outlined buttons"),
            const SizedBox(height: Space.s400),

            // normal
            const LxOutlinedButton(onTap: onTap, label: Text("Send")),
            const SizedBox(height: Space.s400),

            // disabled
            const LxOutlinedButton(onTap: null, label: Text("Send")),
            const SizedBox(height: Space.s400),

            // normal + icon
            const LxOutlinedButton(
              onTap: onTap,
              label: Text("Next"),
              icon: Icon(LxIcons.next),
            ),
            const SizedBox(height: Space.s400),

            // disabled + icon
            const LxOutlinedButton(
              onTap: null,
              label: Text("Next"),
              icon: Icon(LxIcons.next),
            ),
            const SizedBox(height: Space.s400),

            //
            // Filled Buttons
            //
            const SizedBox(height: Space.s400),
            const HeadingText(text: "Filled buttons"),
            const SizedBox(height: Space.s400),

            // normal
            const LxFilledButton(onTap: onTap, label: Text("Send")),
            const SizedBox(height: Space.s400),

            // disabled
            const LxFilledButton(onTap: null, label: Text("Send")),
            const SizedBox(height: Space.s400),

            // moneyGoUp + icon
            LxFilledButton.tonal(
              onTap: onTap,
              label: const Text("Send"),
              icon: const Icon(LxIcons.next),
            ),
            const SizedBox(height: Space.s400),

            // dark + icon
            LxFilledButton.strong(
              onTap: onTap,
              label: const Text("Send"),
              icon: const Icon(LxIcons.next),
            ),
            const SizedBox(height: Space.s400),

            // disabled + icon
            const LxFilledButton(
              onTap: null,
              label: Text("Send"),
              icon: Icon(LxIcons.next),
            ),
            const SizedBox(height: Space.s600),

            //
            // Buttons in a row
            //
            const HeadingText(text: "Buttons in a row"),
            const SizedBox(height: Space.s400),

            const Row(
              children: [
                Expanded(
                  child: LxOutlinedButton(onTap: onTap, label: Text("Cancel")),
                ),
                SizedBox(width: Space.s400),
                Expanded(
                  child: LxFilledButton(
                    onTap: onTap,
                    label: Text("Next"),
                    icon: Icon(LxIcons.next),
                  ),
                ),
              ],
            ),
            const SizedBox(height: Space.s400),

            const Row(
              children: [
                Expanded(
                  child: LxOutlinedButton(onTap: onTap, label: Text("Cancel")),
                ),
                SizedBox(width: Space.s200),
                Expanded(
                  child: LxOutlinedButton(onTap: onTap, label: Text("Skip")),
                ),
                SizedBox(width: Space.s200),
                Expanded(
                  child: LxFilledButton(onTap: onTap, label: Text("Next")),
                ),
              ],
            ),
            const SizedBox(height: Space.s400),

            //
            // WalletActionButton
            //
            const HeadingText(text: "Wallet action buttons"),
            const SizedBox(height: Space.s400),

            const Row(
              mainAxisAlignment: MainAxisAlignment.center,
              spacing: Space.s300,
              children: [
                WalletActionButton(
                  onPressed: onTap,
                  icon: LxIcons.scan,
                  label: "Scan",
                ),
                WalletActionButton(
                  onPressed: onTap,
                  icon: LxIcons.send,
                  label: "Send",
                ),
                WalletActionButton(
                  onPressed: onTap,
                  icon: LxIcons.receive,
                  label: "Receive",
                ),
                WalletActionButton(
                  onPressed: onTap,
                  icon: LxIcons.add,
                  label: "Buy",
                ),
              ],
            ),
            const SizedBox(height: Space.s600),

            //
            // Channel open/close buttons
            //
            const HeadingText(text: "Channel buttons"),
            const SizedBox(height: Space.s400),

            const Row(
              mainAxisAlignment: MainAxisAlignment.center,
              spacing: Space.s400,
              children: [
                ChannelButton(
                  onPressed: onTap,
                  label: "Open",
                  icon: LxIcons.openChannel,
                ),
                ChannelButton(
                  onPressed: onTap,
                  label: "Close",
                  icon: LxIcons.closeChannel,
                ),
              ],
            ),
            const SizedBox(height: Space.s600),

            //
            // ReceivePage buttons
            //
            const HeadingText(text: "Receive page buttons"),
            const SizedBox(height: Space.s400),

            Container(
              decoration: BoxDecoration(
                color: LxColors.grey1000,
                borderRadius: BorderRadius.circular(LxRadius.r300),
              ),
              padding: const EdgeInsets.symmetric(vertical: Space.s400),
              child: const Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  OutlinedButton(
                    onPressed: onTap,
                    style: ButtonStyle(
                      visualDensity: VisualDensity(
                        horizontal: -3.0,
                        vertical: -3.0,
                      ),
                    ),
                    child: Row(
                      mainAxisAlignment: MainAxisAlignment.center,
                      children: [
                        SizedBox(width: Space.s200),
                        Icon(LxIcons.add),
                        SizedBox(width: Space.s200),
                        Text(
                          "Amount",
                          style: TextStyle(fontSize: Fonts.size300),
                        ),
                        SizedBox(width: Space.s400),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: Space.s600),

            const Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                // Copy code
                Padding(
                  padding: EdgeInsets.symmetric(horizontal: Space.s200),
                  child: FilledButton(
                    onPressed: onTap,
                    child: Icon(LxIcons.copy),
                  ),
                ),

                // Share payment URI (w/ share code fallback)
                Padding(
                  padding: EdgeInsets.symmetric(horizontal: Space.s200),
                  child: FilledButton(
                    onPressed: onTap,
                    child: Icon(LxIcons.share),
                  ),
                ),

                // Refresh
                Padding(
                  padding: EdgeInsets.symmetric(horizontal: Space.s200),
                  child: FilledButton(
                    onPressed: onTap,
                    child: Icon(LxIcons.refresh),
                  ),
                ),
              ],
            ),
            const SizedBox(height: Space.s600),

            //
            // Checkboxes
            //
            const HeadingText(text: "Checkboxes"),
            const SizedBox(height: Space.s400),

            // Row of checkbox states
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceEvenly,
              children: [
                // Unchecked
                Column(
                  children: [
                    Checkbox(value: false, onChanged: (_) {}),
                    const Text("Unchecked", style: TextStyle(fontSize: 12)),
                  ],
                ),
                // Checked
                Column(
                  children: [
                    Checkbox(value: true, onChanged: (_) {}),
                    const Text("Checked", style: TextStyle(fontSize: 12)),
                  ],
                ),
                // Disabled unchecked
                const Column(
                  children: [
                    Checkbox(value: false, onChanged: null),
                    Text("Disabled", style: TextStyle(fontSize: 12)),
                  ],
                ),
                // Disabled checked
                const Column(
                  children: [
                    Checkbox(value: true, onChanged: null),
                    Text("Disabled ✓", style: TextStyle(fontSize: 12)),
                  ],
                ),
              ],
            ),
            const SizedBox(height: Space.s400),

            // CheckboxListTile example
            const SubheadingText(text: "CheckboxListTile"),
            const SizedBox(height: Space.s200),

            CheckboxListTile(
              value: false,
              onChanged: (_) {},
              title: const Text("Unchecked list tile"),
              subtitle: const Text("With subtitle text"),
              controlAffinity: ListTileControlAffinity.leading,
            ),
            CheckboxListTile(
              value: true,
              onChanged: (_) {},
              title: const Text("Checked list tile"),
              controlAffinity: ListTileControlAffinity.leading,
            ),
            const CheckboxListTile(
              value: false,
              onChanged: null,
              title: Text("Disabled list tile"),
              controlAffinity: ListTileControlAffinity.leading,
            ),

            const SizedBox(height: Space.s1200),
          ],
        ),
      ),
    );
  }
}

class ModalAsyncFlowDesignPage extends StatelessWidget {
  const ModalAsyncFlowDesignPage({super.key});

  Future<void> openLoadingModal(BuildContext context) async {
    await showDialog(
      context: context,
      builder: (_) => const LoadingSpinnerModal(),
    );
  }

  Future<void> openSuccessModal(BuildContext context) async {
    await showDialog(
      context: context,
      builder: (_) => const SuccessCheckmarkModal(label: "Success"),
    );
  }

  Future<void> showModalAsyncFlowOk(BuildContext context) async {
    final result = await showModalAsyncFlow(
      context: context,
      future: Future.delayed(
        const Duration(milliseconds: 1500),
        () => const Ok("success"),
      ),
    );
    info("startModalAsyncFlowOk: result: $result");
  }

  Future<void> showModalAsyncFlowErr(BuildContext context) async {
    final result = await showModalAsyncFlow(
      context: context,
      future: Future.delayed(
        const Duration(milliseconds: 1500),
        () => const Err(
          "W/WindowOnBackDispatcher(26148): Set 'android:enableOnBackInvokedCallback=\"true\"' in the application manifest.",
        ),
      ),
      errorBuilder: (context, err) => AlertDialog(
        title: const Text("Issue with payment"),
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
    info("startModalAsyncFlowOk: result: $result");
  }

  @override
  Widget build(BuildContext context) {
    return Theme(
      data: LxTheme.light(),
      child: Scaffold(
        appBar: AppBar(
          leadingWidth: Space.appBarLeadingWidth,
          leading: const LxBackButton(isLeading: true),
        ),
        body: Builder(
          builder: (context) => ScrollableSinglePageBody(
            body: [
              const SizedBox(height: Space.s800),

              //
              LxOutlinedButton(
                onTap: () => this.openLoadingModal(context),
                label: const Text("Open loading spinner modal"),
              ),
              const SizedBox(height: Space.s400),

              //
              LxOutlinedButton(
                onTap: () => this.openSuccessModal(context),
                label: const Text("Open success checkmark modal"),
              ),
              const SizedBox(height: Space.s400),

              //
              LxOutlinedButton(
                onTap: () => this.showModalAsyncFlowOk(context),
                label: const Text("Modal async flow (ok)"),
              ),
              const SizedBox(height: Space.s400),

              //
              LxOutlinedButton(
                onTap: () => this.showModalAsyncFlowErr(context),
                label: const Text("Modal async flow (err)"),
              ),
              const SizedBox(height: Space.s400),
            ],
          ),
        ),
      ),
    );
  }
}

class MarkdownPage extends StatelessWidget {
  const MarkdownPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: Theme(
        data: LxTheme.light(),
        child: ScrollableSinglePageBody(
          body: [
            MarkdownBody(
              data: '''
# ACME protocol

ACME is a protocol for automated provisioning of **web PKI certificates**, which are
just certs bound to public domains and endorsed by web root CAs like Let's Encrypt.

## Why

Before ACME, web service operators had to *manually update their web certs*.
This error prone and time-consuming process meant that many sites either:

1. Didn't use HTTPS at all, reducing security.
2. Used multi-year long cert expirations, increasing the danger when a cert was compromised.
3. Forgot to renew their certs when they expired, leading to outages.

At worst, they still serve as reasonable
_approximations_ of the actual values.

[Source](source)
''',
              styleSheet: LxTheme.buildMarkdownStyle(),
            ),
          ],
        ),
      ),
    );
  }
}

/// View [SplitAmountText] with various currencies, locales, and values.
class SplitAmountTextPage extends StatelessWidget {
  const SplitAmountTextPage({super.key});

  @override
  Widget build(BuildContext context) {
    final TextStyle style = Fonts.fontUI.copyWith(
      fontSize: Fonts.size600,
      color: LxColors.foreground,
      fontVariations: [Fonts.weightMedium],
      fontFeatures: [Fonts.featTabularNumbers],
      // fontFeatures: [Fonts.featDisambugation],
    );

    // const double amount = 0.0;
    // const double amount = 3.50;
    // const double amount = 10463;
    const double amount = 1801.96;
    // const double amount = 255.01;

    Widget forLocaleFiat(String locale, String fiatName) => Padding(
      padding: const EdgeInsets.only(bottom: Space.s100),
      child: SplitAmountText(
        amount: amount,
        fiatName: fiatName,
        style: style,
        locale: locale,
      ),
    );

    Widget forLocale(String locale) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Align(
          alignment: Alignment.topLeft,
          child: HeadingText(text: locale),
        ),
        //
        forLocaleFiat(locale, "USD"),
        forLocaleFiat(locale, "EUR"),
        forLocaleFiat(locale, "MXN"),
        forLocaleFiat(locale, "RUB"),
        const SizedBox(height: Space.s100),
        //
        forLocaleFiat(locale, "ETB"),
        forLocaleFiat(locale, "DKK"),
        const SizedBox(height: Space.s100),
        //
        forLocaleFiat(locale, "JPY"),
        forLocaleFiat(locale, "KRW"),
        const SizedBox(height: Space.s300),
      ],
    );

    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: Theme(
        data: LxTheme.light(),
        child: ScrollableSinglePageBody(
          body: [
            const HeadingText(text: "SplitAmountText"),
            const SubheadingText(text: "Listed by locale"),
            const SizedBox(height: Space.s400),
            forLocale("en_US"),
            forLocale("fr_FR"),
            forLocale("nb"),
            forLocale("ja"),
            forLocale("ru"),
            forLocale("am"),
            forLocale("th"),
            forLocale("hi"),
            forLocale("es_MX"),
          ],
        ),
      ),
    );
  }
}

class FilledTextPlaceholderPage extends StatelessWidget {
  const FilledTextPlaceholderPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: Theme(
        data: LxTheme.light(),
        child: const ScrollableSinglePageBody(
          body: [
            HeadingText(text: "FilledTextPlaceholder"),
            SubheadingText(text: "Align by baseline should work"),
            SizedBox(height: Space.s700),
            Row(
              mainAxisSize: MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.start,
              textBaseline: TextBaseline.alphabetic,
              crossAxisAlignment: CrossAxisAlignment.baseline,
              children: [
                Text("Kjg", style: Fonts.fontUI),
                SizedBox(width: Space.s200),
                FilledTextPlaceholder(width: Space.s700, style: Fonts.fontUI),
                SizedBox(width: Space.s200),
                FilledTextPlaceholder(width: Space.s900, style: Fonts.fontLogo),
                SizedBox(width: Space.s200),
                Text("Ref", style: Fonts.fontLogo),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Debug the [ChannelBalanceBarRow] widget for various values and widths
class ChannelBalanceBarRowPage extends StatelessWidget {
  const ChannelBalanceBarRowPage({super.key});

  @override
  Widget build(BuildContext context) {
    const values = [0.00, 0.01, 0.05, 0.25, 0.50, 0.75, 0.95, 0.99, 1.00];
    const widths = [0.00, 0.01, 0.05, 0.25, 0.50, 0.75, 0.95, 0.99, 1.00];

    List<Widget> channelBars = [];
    for (final isUsable in [true, false]) {
      for (final width in widths) {
        channelBars.add(
          Padding(
            padding: const EdgeInsets.symmetric(vertical: Space.s100),
            child: Text("width = $width"),
          ),
        );

        for (final value in values) {
          channelBars.add(
            Padding(
              padding: const EdgeInsets.symmetric(vertical: Space.s100),
              child: ChannelBalanceBarRow(
                value: value,
                width: width,
                isUsable: isUsable,
              ),
            ),
          );
        }
        channelBars.add(const SizedBox(height: Space.s400));
      }
    }

    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: ScrollableSinglePageBody(
        body: [
          const HeadingText(text: "ChannelBalanceBarPage"),
          const SubheadingText(
            text:
                "Ensure channel balance bars look good at all values and sizes",
          ),
          const SizedBox(height: Space.s700),
          const Padding(
            padding: EdgeInsets.symmetric(vertical: Space.s200),
            child: ChannelBalanceBarRow(value: 0.5, width: 1.0, isUsable: true),
          ),
          const Padding(
            padding: EdgeInsets.symmetric(vertical: Space.s200),
            child: ChannelBalanceBarRow(value: 0.5, width: 0.5, isUsable: true),
          ),
          const SizedBox(height: Space.s400),
          ...channelBars,
        ],
      ),
    );
  }
}

class ErrorMessageSectionPage extends StatefulWidget {
  const ErrorMessageSectionPage({super.key});

  @override
  State<ErrorMessageSectionPage> createState() =>
      _ErrorMessageSectionPageState();
}

class _ErrorMessageSectionPageState extends State<ErrorMessageSectionPage> {
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  @override
  void dispose() {
    this.errorMessage.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    const short1 = ErrorMessage(
      title: "We couldn't find any Lexe Wallet backups for this account",
    );
    const short2 = ErrorMessage(message: "Unrecognized payment code");
    const long1 = ErrorMessage(
      title: "Failed to send payment",
      message:
          "Could not find route to recipient\n\nCaused by:\n  1. Failed to find a path to the given destination",
    );
    const long2 = ErrorMessage(
      title: "There was an error connecting your Google Drive",
      message:
          "Auth code exchange failed\n\nCaused by:\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off\n  1. stacktrace error gets cut off",
    );
    const long3 = ErrorMessage(
      title: "Failed to send payment",
      message:
          "[106=Command] Already tried to pay this invoice: Error handling new payment: Payment already exists: finalized",
    );
    // Test overflow checking at boundaries (this is device specific atm)
    const title1 = ErrorMessage(
      title:
          "123456789012345678901234567890123456789012345678901234567890123456789012345",
    );
    const message1 = ErrorMessage(
      message: "12345678901234567890123456789012345678901234",
    );

    Widget testButton(String name, ErrorMessage? error) => Expanded(
      child: LxFilledButton(
        onTap: () => this.errorMessage.value = error,
        label: Text(name),
      ),
    );

    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: ScrollableSinglePageBody(
        body: [
          const HeadingText(text: "ErrorMessageSectionPage"),
          const SubheadingText(text: "Design error message display"),
          const SizedBox(height: Space.s600),
          ValueListenableBuilder(
            valueListenable: this.errorMessage,
            builder: (context, errorMessage, _child) =>
                ErrorMessageSection(errorMessage),
          ),
        ],
        bottom: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              children: [
                testButton("None", null),
                const SizedBox(width: Space.s200),
                testButton("Short1", short1),
                const SizedBox(width: Space.s200),
                testButton("Short2", short2),
              ],
            ),
            const SizedBox(height: Space.s200),
            Row(
              children: [
                testButton("Long1", long1),
                const SizedBox(width: Space.s200),
                testButton("Long2", long2),
                const SizedBox(width: Space.s200),
                testButton("Long3", long3),
              ],
            ),
            const SizedBox(height: Space.s200),
            Row(
              children: [
                testButton("Message1", message1),
                const SizedBox(width: Space.s200),
                testButton("Title1", title1),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Test the [save_file.openDialog] function
class SaveFilePage extends StatelessWidget {
  const SaveFilePage({super.key});

  Future<void> saveFile(BuildContext context) async {
    info("Saving file...");

    const dataStr = '{"foo": "bar"}';
    final res = await save_file.openDialog(
      filename: "foo.json",
      data: utf8.encode(dataStr),
    );

    info("File save result: $res");
  }

  @override
  Widget build(BuildContext context) {
    return Theme(
      data: LxTheme.light(),
      child: Scaffold(
        appBar: AppBar(
          leadingWidth: Space.appBarLeadingWidth,
          leading: const LxBackButton(isLeading: true),
        ),
        body: Builder(
          builder: (context) => ScrollableSinglePageBody(
            body: [
              const SizedBox(height: Space.s800),

              // Save file button
              LxOutlinedButton(
                onTap: () => this.saveFile(context),
                label: const Text("Save file"),
              ),
              const SizedBox(height: Space.s400),
            ],
          ),
        ),
      ),
    );
  }
}

/// View all [WalletBanner] variants for each [WalletFundingState].
class WalletBannerPage extends StatelessWidget {
  const WalletBannerPage({super.key});

  static void onTap() {
    info("Banner tapped");
  }

  static Widget _label(String text) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: Space.s600),
    child: Text(
      text,
      style: const TextStyle(
        fontVariations: [Fonts.weightSemiBold],
        color: LxColors.fgSecondary,
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: const LxBackButton(isLeading: true),
        leadingWidth: Space.appBarLeadingWidth,
      ),
      body: ScrollableSinglePageBody(
        padding: EdgeInsets.zero,
        body: [
          const Padding(
            padding: EdgeInsets.symmetric(horizontal: Space.s600),
            child: HeadingText(text: "WalletBanner"),
          ),
          const Padding(
            padding: EdgeInsets.symmetric(horizontal: Space.s600),
            child: SubheadingText(
              text: "Banners shown based on wallet funding state",
            ),
          ),
          const SizedBox(height: Space.s600),

          // NonFunded
          _label("NonFunded"),
          const SizedBox(height: Space.s200),
          WalletBanner.nonFunded(onTap: onTap),
          const SizedBox(height: Space.s500),

          // OnChainDeposited
          _label("OnChainDeposited"),
          const SizedBox(height: Space.s200),
          WalletBanner.onChainDeposited(onTap: onTap),
          const SizedBox(height: Space.s500),

          // ChannelOpening
          _label("ChannelOpening"),
          const SizedBox(height: Space.s200),
          WalletBanner.channelOpening(onTap: onTap),
          const SizedBox(height: Space.s500),

          // ChannelReserveNotMet
          _label("ChannelReserveNotMet"),
          const SizedBox(height: Space.s200),
          WalletBanner.channelReserveNotMet(onTap: onTap),
          const SizedBox(height: Space.s500),

          // Note about Funded state
          _label("Funded (no banner)"),
        ],
      ),
    );
  }
}
