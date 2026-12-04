/// Mocks for various app services. These are used when the app is run in design
/// mode.
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:app_rs_dart/ffi/api.dart'
    show
        Balance,
        CancelPaymentRequest,
        CloseChannelPreflightResponse,
        CloseChannelRequest,
        CreateClientRequest,
        CreateClientResponse,
        CreateInvoiceRequest,
        CreateInvoiceResponse,
        CreateOfferRequest,
        CreateOfferResponse,
        FeeEstimate,
        FiatRate,
        FiatRates,
        GetHumanBitcoinAddressResponse,
        ListChannelsResponse,
        NodeInfo,
        OnchainDescriptors,
        OnchainDescriptorsInfo,
        OpenChannelPreflightRequest,
        OpenChannelPreflightResponse,
        OpenChannelRequest,
        OpenChannelResponse,
        PayInvoicePreflightRequest,
        PayInvoicePreflightResponse,
        PayInvoiceRequest,
        PayInvoiceResponse,
        PayOfferPreflightRequest,
        PayOfferPreflightResponse,
        PayOfferRequest,
        PayOfferResponse,
        PayOnchainPreflightRequest,
        PayOnchainPreflightResponse,
        PayOnchainRequest,
        PayOnchainResponse,
        PaymentSyncSummary,
        RevokeClientRequest,
        UpdatePersonalNote,
        UpdateUserSettingsRequest,
        UserSettings,
        WithdrawLnurlRequest;
import 'package:app_rs_dart/ffi/app.dart'
    show App, AppHandle, WritebackDbRsSettingsRs;
import 'package:app_rs_dart/ffi/app_data.dart'
    show AppData, AppDataDb, WritebackDbRsAppDataRs;
import 'package:app_rs_dart/ffi/settings.dart'
    show OnboardingStatus, Settings, SettingsDb, WalletFundingState;
import 'package:app_rs_dart/ffi/types.dart'
    show
        AppUserInfo,
        AuthMethod_LexeConnect,
        AuthMethod_LnurlAuth,
        BackupInfo,
        BestPaymentUriMethods,
        BitcoinOrFiat,
        Budget,
        BudgetInfo,
        BudgetReset,
        BudgetResetInfo,
        BudgetResetInterval,
        ClaimMethod_LnurlWithdraw,
        Config,
        CredentialDecision,
        CredentialRequest,
        GDriveSignupCredentials,
        GDriveStatus,
        Invoice,
        LnurlAuthAction,
        LnurlAuthRequest,
        LnurlPay,
        LnurlPayRequest,
        LnurlPayRequestMetadata,
        LnurlWithdrawRequest,
        LxChannelDetails,
        Network,
        Offer,
        Onchain,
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
        PaymentKind_Spontaneous,
        PaymentKind_WaivedChannelFee,
        PaymentMethod_Invoice,
        PaymentMethod_LnurlPay,
        PaymentMethod_Offer,
        PaymentMethod_Onchain,
        PaymentStatus,
        PaymentUpdatedIndex,
        RequesterBranding,
        RequesterDisplay,
        RevocableClient,
        RootSeed,
        Scope,
        ShortPayment,
        Username;
import 'package:app_rs_dart/ffi/types.ext.dart' show PaymentExt;
import 'package:app_rs_dart/lib.dart' show U8Array32;
import 'package:collection/collection.dart';
import 'package:lexeapp/result.dart';
import 'package:lexeapp/route/restore.dart' show RestoreApi;
import 'package:lexeapp/route/signup.dart' show SignupApi;
import 'package:lexeapp/service/root_seed_store.dart' show RootSeedStore;

// TODO(phlip9): unhack
// TODO(phlip9): add a `App::mock` constructor?
class MockApp extends App {
  // This makes a fake `RustOpaque<App>` w/ a null pointer. Super hacky, but frb
  // will at least panic if we accidentally call a native method.
  MockApp();

  @override
  void dispose() {}

  @override
  bool get isDisposed => false;
}

// TODO(phlip9): unhack
class MockAppHandle extends AppHandle {
  MockAppHandle({
    required this.balance,
    required this.payments,
    required this.channels,
    this.walletFundingState,
    this.gDriveStatus = const GDriveStatus.ok(),
  }) : assert(payments.isSortedBy((payment) => payment.index.field0)),
       assert(balance.totalSats == balance.lightningSats + balance.onchainSats),
       super(inner: MockApp());

  /// Optional funding state to return from settings.
  final WalletFundingState? walletFundingState;
  final GDriveStatus gDriveStatus;

  /// The settings [getUserSettings] returns.
  UserSettings userSettings = userSettingsDefault;

  // Wallet balance
  Balance balance;

  // Some sample payments
  List<Payment> payments;

  // Some sample channels
  List<LxChannelDetails> channels;

  @override
  SettingsDb settingsDb() =>
      MockSettingsDb(walletFundingState: this.walletFundingState);

  @override
  AppDataDb appDataDb() => MockAppDataDb();

  @override
  Future<void> provision() =>
      Future.delayed(const Duration(milliseconds: 500), () {});

  @override
  AppUserInfo walletUser() => const AppUserInfo(
    userPk: "52b999003525a3d905f9916eff26cee6625a3976fc25270ce5b3e79aa3c16f45",
    nodePk:
        "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b",
    nodePkProof:
        "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b46304402206f762d23d206f3af2ffa452a71a11bca3df68838408851ab77931d7eb7fa1ef6022057141408428d6885d00ca6ca50e6d702aeab227c1550135be5fce4af4e726736",
  );

  @override
  Future<NodeInfo>
  nodeInfo() => Future.delayed(const Duration(milliseconds: 1000), () {
    return NodeInfo(
      nodePk:
          "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b",
      version: "1.2.3",
      measurement:
          "1d97c2c837b09ec7b0e0b26cb6fa9a211be84c8fdb53299cc9ee8884c7a25ac1",
      balance: this.balance,
    );
  });

  @override
  Future<ListChannelsResponse> listChannels() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => ListChannelsResponse(channels: this.channels),
  );

  @override
  Future<UserSettings> getUserSettings() => Future.value(this.userSettings);

  @override
  Future<UserSettings> updateUserSettings({
    required UpdateUserSettingsRequest req,
  }) async {
    final current = await this.getUserSettings();
    this.userSettings = UserSettings(
      autoWithdrawAddress:
          req.autoWithdrawAddress ?? current.autoWithdrawAddress,
      autoWithdrawPaused: req.autoWithdrawPaused ?? current.autoWithdrawPaused,
      autoWithdrawThresholdSats:
          req.autoWithdrawThresholdSats ?? current.autoWithdrawThresholdSats,
      preferredFiatCurrency:
          req.preferredFiatCurrency ?? current.preferredFiatCurrency,
    );
    return this.userSettings;
  }

  @override
  Future<OpenChannelPreflightResponse> openChannelPreflight({
    required OpenChannelPreflightRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => const OpenChannelPreflightResponse(feeEstimateSats: 123),
  );

  @override
  Future<OpenChannelResponse> openChannel({required OpenChannelRequest req}) =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => OpenChannelResponse(channelId: this.channels[1].channelId),
      );

  @override
  Future<void> closeChannel({required CloseChannelRequest req}) =>
      Future.delayed(const Duration(milliseconds: 1000), () {});

  @override
  Future<CloseChannelPreflightResponse> closeChannelPreflight({
    required CloseChannelRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => const CloseChannelPreflightResponse(feeEstimateSats: 1100),
  );

  @override
  Future<FiatRates> fiatRates() =>
      Future.delayed(const Duration(milliseconds: 2000), FiatRates.dummy);

  @override
  Future<PayOnchainResponse> payOnchain({
    required PayOnchainRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1200),
    () => const PayOnchainResponse(
      index: PaymentCreatedIndex(
        field0:
            "0000001687385080000-os_238eb9f1b1db5e39877da642126783e2d6a043e047bbbe8872df3e7fdc3dca68",
      ),
    ),
  );

  @override
  Future<PayOnchainPreflightResponse> payOnchainPreflight({
    required PayOnchainPreflightRequest req,
  }) => Future.delayed(
    const Duration(seconds: 1),
    () => const PayOnchainPreflightResponse(
      high: FeeEstimate(amountSats: 849),
      normal: FeeEstimate(amountSats: 722),
      background: FeeEstimate(amountSats: 563),
    ),
    // () => throw FfiError("Request timed out").toFfi(),
  );

  @override
  Future<String> getNextUnusedAddress() => Future.delayed(
    const Duration(milliseconds: 1200),
    () => "bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl",
  );

  @override
  Future<CreateInvoiceResponse> createInvoice({
    required CreateInvoiceRequest req,
  }) {
    final now = DateTime.now();
    final createdAt = now.millisecondsSinceEpoch;
    final expiresAt = now
        .add(Duration(seconds: req.expirySecs))
        .millisecondsSinceEpoch;

    final dummy = dummyLnInvoiceInboundPendingToComplete.invoice!;

    return Future.delayed(
      const Duration(milliseconds: 1000),
      () => CreateInvoiceResponse(
        invoice: Invoice(
          string: dummy.string,
          createdAt: createdAt,
          expiresAt: expiresAt,
          amountSats: req.amountSats,
          description: req.description,
          payeePubkey: dummy.payeePubkey,
        ),
      ),
    );
  }

  @override
  Future<PayInvoiceResponse> payInvoice({
    required PayInvoiceRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1200),
    () => const PayInvoiceResponse(
      index: PaymentCreatedIndex(
        field0:
            "0000001686744442000-ln_6973b3c58738403ceb3fccec470365a44361f34f4c2664ccae04f0f39fe71dc0",
      ),
    ),
  );

  @override
  Future<PayInvoicePreflightResponse> payInvoicePreflight({
    required PayInvoicePreflightRequest req,
  }) => Future.delayed(
    const Duration(seconds: 1),
    // () => throw FfiError("Request timed out").toFfi(),
    () => PayInvoicePreflightResponse(
      amountSats: req.fallbackAmountSats ?? 9999,
      feesSats: 123,
      ldkRoute: Uint8List(0),
    ),
  );

  @override
  Future<CreateOfferResponse> createOffer({required CreateOfferRequest req}) {
    final expirySecs = req.expirySecs;
    final expiresAt = (expirySecs != null)
        ? DateTime.now()
              .add(Duration(seconds: expirySecs))
              .millisecondsSinceEpoch
        : null;

    return Future.delayed(
      const Duration(milliseconds: 1000),
      () => CreateOfferResponse(
        offer: Offer(
          string:
              "lno1zrxq8pjw7qjlm68mtp7e3yvxee4y5xrgjhhyf2fxhlphpckrvevh50u0qdp2nyl5lh362fu4r6ycw59tul97ptq57j9mhusk4dyqed0nytnzyqsz0qduahca4eryls267a72a4rtcnk4p6ululyvg7a7pdczg8ha8e6qqval7cremj65ut2k087xdhay6qvv0dtljppyd80zyj68f748jt569nutyznpf9qms39a06ecl0tw9w6ky9xpqd4k7hl4phttq9lkdrhjffv08tc04yxf4pfexypwt0e8zlmdeuf4qqqsdt4qevd84nlmks62nzzz9swwpu",
          expiresAt: expiresAt,
          minAmountSats: req.minAmountSats,
          description: req.description,
        ),
      ),
    );
  }

  @override
  Future<PayOfferResponse> payOffer({required PayOfferRequest req}) =>
      Future.delayed(
        const Duration(milliseconds: 1200),
        () => PayOfferResponse(index: dummyOfferOutboundPayment01.index),
      );

  @override
  Future<PayOfferPreflightResponse> payOfferPreflight({
    required PayOfferPreflightRequest req,
  }) => Future.delayed(
    const Duration(seconds: 1),
    // () => throw FfiError("Request timed out").toFfi(),
    () => PayOfferPreflightResponse(
      amountSats: req.amountSats,
      feesSats: 123,
      invoice: Uint8List(0),
      ldkRoute: Uint8List(0),
    ),
  );

  @override
  Future<Payment> withdrawLnurl({required WithdrawLnurlRequest req}) =>
      Future.delayed(
        const Duration(seconds: 1),
        () => dummyInvoiceInboundCompleted04.copyWith(
          amountSats: req.amountMsat ~/ 1000,
          personalNote: req.personalNote,
        ),
      );

  @override
  Future<String> listBroadcastedTxs() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => '''
[
  {
    "txid": "5b048ac8145854c7e71c91d9240056c3a7b36a7f2de7d5e73c8f9a0b1d2e3f4a",
    "tx": "02000000000101017ff733112b14139b0e5d4e3c2b1a0f8e7d6c5b4a39281706f5e4d3c2b1a0f0000000001716001429324fc927e0fcae78cfea47b69ff938d87e8a26ffffffff0130750000000000001600141234567890123456789012345678901234567802473044022012345678901234567890123456789012345678901234567890123456789012340220abcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcd012102abcdef1234567890abcdef1234567890abcdef1234567890abcdef123456789000000000",
    "created_at": 1760127289784,
    "total_outputs": {
      "sats": 98830
    },
    "output_destinations": [
      "bcrt1q70apjn9dtgum7hq6w906p5np40zqvj9llah36v"
    ],
    "inputs": [
      "29324fc927e0fcae78cfea47b69ff938d87e8a26:0"
    ],
    "confirmation_block_height": null
  },
  {
    "txid": "5b048ac8145854c7e71c91d9240056c3a7b36a7f2de7d5e73c8f9a0b1d2e3f4a",
    "tx": "02000000000101017ff733112b14139b0e5d4e3c2b1a0f8e7d6c5b4a39281706f5e4d3c2b1a0f0000000001716001429324fc927e0fcae78cfea47b69ff938d87e8a26ffffffff0130750000000000001600141234567890123456789012345678901234567802473044022012345678901234567890123456789012345678901234567890123456789012340220abcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcd012102abcdef1234567890abcdef1234567890abcdef1234567890abcdef123456789000000000",
    "created_at": 1760127289784,
    "total_outputs": {
      "sats": 98830
    },
    "output_destinations": [
      "bcrt1q70apjn9dtgum7hq6w906p5np40zqvj9llah36v"
    ],
    "inputs": [
      "29324fc927e0fcae78cfea47b69ff938d87e8a26:0"
    ],
    "confirmation_block_height": null
  }
]
''',
  );

  @override
  Future<OnchainDescriptorsInfo> onchainDescriptors() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => const OnchainDescriptorsInfo(
      current: OnchainDescriptors(
        multipathDescriptor:
            "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/<0;1>/*)#c8v4zjyh",
        externalDescriptor:
            "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/0/*)#dwvchw0k",
        internalDescriptor:
            "wpkh([be83839f/84'/0'/0']xpub6DCQ1YcqvZtSwGWMrwHELPehjWV3f2MGZ69yBADTxFEUAoLwb5Mp5GniQK6tTp3AgbngVz9zEFbBJUPVnkG7LFYt8QMTfbrNqs6FNEwAPKA/1/*)#u6fe2mlw",
        accountZpub:
            "zpub6rrvcsxgDvyQdrtbXerUkZqi5SmwYGLGPKCQjx1EiFzEGzyQ6PgwKQ6zSj24TdM1Vt2HzwM79aJH53cdE968viv5s5kJqRVMPKDY9QSoz9J",
      ),
      legacy: null,
      // // Uncomment to see page also with legacy descriptors.
      // legacy: OnchainDescriptors(
      //   multipathDescriptor:
      //       "wpkh([73c5da0a/84'/0'/0']xpub6CatWdiZiodmUeTDp8LT5or8nmbKNcuyvz7WyksVFkKB4RHwCD3XyuvPEbvqAQY3rAPshWcMLoP2fMFMKHPJ4ZeZXYVUhLv1VMrjPC7PW6V/<0;1>/*)#hpg6d6w2",
      //   externalDescriptor:
      //       "wpkh([73c5da0a/84'/0'/0']xpub6CatWdiZiodmUeTDp8LT5or8nmbKNcuyvz7WyksVFkKB4RHwCD3XyuvPEbvqAQY3rAPshWcMLoP2fMFMKHPJ4ZeZXYVUhLv1VMrjPC7PW6V/0/*)#wc3n3van",
      //   internalDescriptor:
      //       "wpkh([73c5da0a/84'/0'/0']xpub6CatWdiZiodmUeTDp8LT5or8nmbKNcuyvz7WyksVFkKB4RHwCD3XyuvPEbvqAQY3rAPshWcMLoP2fMFMKHPJ4ZeZXYVUhLv1VMrjPC7PW6V/1/*)#lv5jvedt",
      //   accountZpub:
      //       "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs",
      // ),
    ),
  );

  @override
  Future<BackupInfo> backupInfo() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => BackupInfo(gdriveStatus: this.gDriveStatus),
  );
  @override
  Future<void> setupGdrive({
    required GDriveSignupCredentials gdriveSignupCredentials,
  }) => Future.delayed(const Duration(milliseconds: 1000), () {});

  PaymentUpdatedIndex? latestUpdatedIndex() {
    final index = this.payments
        .map((payment) => payment.updatedIndex().field0)
        .maxOrNull;
    return index == null ? null : PaymentUpdatedIndex(field0: index);
  }

  @override
  Future<PaymentSyncSummary> syncPayments() => Future.delayed(
    const Duration(milliseconds: 1500),
    () => PaymentSyncSummary(
      latestUpdatedIndex: this.latestUpdatedIndex(),
      numNew: 0,
      numUpdated: 0,
    ),
  );

  @override
  Payment? getPaymentByCreatedIndex({required PaymentCreatedIndex createdIdx}) {
    return this.payments.firstWhereOrNull(
      (payment) => payment.index == createdIdx,
    );
  }

  ShortPayment? _getByScrollIndex({
    required bool Function(Payment) filter,
    required int scrollIdx,
  }) {
    final result = this
        .payments
        .reversed // can't `reversed` after .indexed...
        .where(filter)
        .elementAtOrNull(scrollIdx);
    if (result == null) return null;
    return result.intoShort();
  }

  @override
  ShortPayment? getShortPaymentByScrollIndex({required int scrollIdx}) =>
      this._getByScrollIndex(filter: (_) => true, scrollIdx: scrollIdx);

  @override
  ShortPayment? getPendingShortPaymentByScrollIndex({required int scrollIdx}) =>
      this._getByScrollIndex(
        filter: (payment) => payment.isPending(),
        scrollIdx: scrollIdx,
      );

  @override
  ShortPayment? getPendingNotJunkShortPaymentByScrollIndex({
    required int scrollIdx,
  }) => this._getByScrollIndex(
    filter: (payment) => payment.isPendingNotJunk(),
    scrollIdx: scrollIdx,
  );

  @override
  ShortPayment? getFinalizedShortPaymentByScrollIndex({
    required int scrollIdx,
  }) => this._getByScrollIndex(
    filter: (payment) => payment.isFinalized(),
    scrollIdx: scrollIdx,
  );

  @override
  ShortPayment? getFinalizedNotJunkShortPaymentByScrollIndex({
    required int scrollIdx,
  }) => this._getByScrollIndex(
    filter: (payment) => payment.isFinalizedNotJunk(),
    scrollIdx: scrollIdx,
  );

  @override
  int getNumPayments() => this.payments.length;

  @override
  int getNumPendingPayments() =>
      this.payments.where((payment) => payment.isPending()).length;

  @override
  int getNumPendingNotJunkPayments() =>
      this.payments.where((payment) => payment.isPendingNotJunk()).length;

  @override
  int getNumFinalizedPayments() =>
      this.payments.where((payment) => payment.isFinalized()).length;

  @override
  int getNumFinalizedNotJunkPayments() =>
      this.payments.where((payment) => payment.isFinalizedNotJunk()).length;

  @override
  Future<void> updatePersonalNote({required UpdatePersonalNote req}) =>
      Future.delayed(const Duration(milliseconds: 1000), () => ());

  @override
  Future<void> cancelPayment({required CancelPaymentRequest req}) =>
      Future.delayed(const Duration(milliseconds: 1000), () => ());

  @override
  Future<CreateClientResponse> createClient({
    required CreateClientRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => const CreateClientResponse(
      pubkey:
          "7088af1fc12ab04ad6dd165bc3a3c5eb3062b411a2f55a166b0e400b390fe4db",
      credentials:
          "eyJsZXhlX2F1dGhfdG9rZW4iOiI5ZFRDVXZDOHk3cWNOeVVicXluejNud0lRUUhiUXFQVktlTWhYVWoxQWZyLXZnajlFMjE3XzJ0Q1MxSVFNN0xGcWZCVUM4RWM5ZmNiLWRRaUNSeTZvdDJGTi1rUjYwZWRSRkpVenRBYTJSeGFvMVEwQlMxczZ2RThncmdmaE1ZSUFKRExNV2dBQUFBQVNFNHphQUFBQUFCcGFXbHBhV2xwYVdscGFXbHBhV2xwYVdscGFXbHBhV2xwYVdscGFXbHBhUUUiLCJjbGllbnRfcGsiOiI3MDg4YWYxZmMxMmFiMDRhZDZkZDE2NWJjM2EzYzVlYjMwNjJiNDExYTJmNTVhMTY2YjBlNDAwYjM5MGZlNGRiIiwiY2xpZW50X2tleV9kZXIiOiIzMDUzMDIwMTAxMzAwNTA2MDMyYjY1NzAwNDIyMDQyMDBmNTgwZDM0NjFjNGVhMGIzNmI4MzZkNDUxYzFjMTk5ZWUzZTA2NDZhZDBkNjQyMzUzNzk3MzlkNjg2OTkyODlhMTIzMDMyMTAwNzA4OGFmMWZjMTJhYjA0YWQ2ZGQxNjViYzNhM2M1ZWIzMDYyYjQxMWEyZjU1YTE2NmIwZTQwMGIzOTBmZTRkYiIsImNsaWVudF9jZXJ0X2RlciI6IjMwODIwMTgzMzA4MjAxMzVhMDAzMDIwMTAyMDIxNDQwYmVkYzU2ZDAzZDZiNTJmMjg0MmQ2NGRmOTBkMDJkNmRhMzZhNWIzMDA1MDYwMzJiNjU3MDMwNTYzMTBiMzAwOTA2MDM1NTA0MDYwYzAyNTU1MzMxMGIzMDA5MDYwMzU1MDQwODBjMDI0MzQxMzExMTMwMGYwNjAzNTUwNDBhMGMwODZjNjU3ODY1MmQ2MTcwNzAzMTI3MzAyNTA2MDM1NTA0MDMwYzFlNGM2NTc4NjUyMDcyNjU3NjZmNjM2MTYyNmM2NTIwNjk3MzczNzU2OTZlNjcyMDQzNDEyMDYzNjU3Mjc0MzAyMDE3MGQzNzM1MzAzMTMwMzEzMDMwMzAzMDMwMzA1YTE4MGYzNDMwMzkzNjMwMzEzMDMxMzAzMDMwMzAzMDMwNWEzMDUyMzEwYjMwMDkwNjAzNTUwNDA2MGMwMjU1NTMzMTBiMzAwOTA2MDM1NTA0MDgwYzAyNDM0MTMxMTEzMDBmMDYwMzU1MDQwYTBjMDg2YzY1Nzg2NTJkNjE3MDcwMzEyMzMwMjEwNjAzNTUwNDAzMGMxYTRjNjU3ODY1MjA3MjY1NzY2ZjYzNjE2MjZjNjUyMDYzNmM2OTY1NmU3NDIwNjM2NTcyNzQzMDJhMzAwNTA2MDMyYjY1NzAwMzIxMDA3MDg4YWYxZmMxMmFiMDRhZDZkZDE2NWJjM2EzYzVlYjMwNjJiNDExYTJmNTVhMTY2YjBlNDAwYjM5MGZlNGRiYTMxNzMwMTUzMDEzMDYwMzU1MWQxMTA0MGMzMDBhODIwODZjNjU3ODY1MmU2MTcwNzAzMDA1MDYwMzJiNjU3MDAzNDEwMDdiMTdiYzk1MzgyNjdiMzU0ZjA3MjZkODljYjFlYzMxMGIxMDJlNDIyYWI5Njk2Yjg3ZDlhZTcwMGNlZjJlODNjMTM2NmQwYWQxOTAzNWQ5ZTNlZDA0Y2Y1ZjdmMDVkZWY2OGE3MWRlMjEyYjg5ODM0NDc3OTQyYWU3NjNhMjBmIiwiY2FfY2VydF9kZXIiOiIzMDgyMDFiYTMwODIwMTZjYTAwMzAyMDEwMjAyMTQwY2RjYzJkMGVhM2MzMjI4MDc1OWNkNGFiN2E1MzBmNDNiODAwMjA5MzAwNTA2MDMyYjY1NzAzMDU2MzEwYjMwMDkwNjAzNTUwNDA2MGMwMjU1NTMzMTBiMzAwOTA2MDM1NTA0MDgwYzAyNDM0MTMxMTEzMDBmMDYwMzU1MDQwYTBjMDg2YzY1Nzg2NTJkNjE3MDcwMzEyNzMwMjUwNjAzNTUwNDAzMGMxZTRjNjU3ODY1MjA3MjY1NzY2ZjYzNjE2MjZjNjUyMDY5NzM3Mzc1Njk2ZTY3MjA0MzQxMjA2MzY1NzI3NDMwMjAxNzBkMzczNTMwMzEzMDMxMzAzMDMwMzAzMDMwNWExODBmMzQzMDM5MzYzMDMxMzAzMTMwMzAzMDMwMzAzMDVhMzA1NjMxMGIzMDA5MDYwMzU1MDQwNjBjMDI1NTUzMzEwYjMwMDkwNjAzNTUwNDA4MGMwMjQzNDEzMTExMzAwZjA2MDM1NTA0MGEwYzA4NmM2NTc4NjUyZDYxNzA3MDMxMjczMDI1MDYwMzU1MDQwMzBjMWU0YzY1Nzg2NTIwNzI2NTc2NmY2MzYxNjI2YzY1MjA2OTczNzM3NTY5NmU2NzIwNDM0MTIwNjM2NTcyNzQzMDJhMzAwNTA2MDMyYjY1NzAwMzIxMDBjOTM2ZDhlNzhiMDc4ZDkyODQ5YWRjMzYyZGVjYzNlYTMxNzA1ZTQ0ODZiZDAwZDgxYmU2NGFmZDYzZTg4NzU5YTM0YTMwNDgzMDEzMDYwMzU1MWQxMTA0MGMzMDBhODIwODZjNjU3ODY1MmU2MTcwNzAzMDFkMDYwMzU1MWQwZTA0MTYwNDE0MGNkY2MyZDBlYTNjMzIyODA3NTljZDRhYjdhNTMwZjQzYjgwMDIwOTMwMTIwNjAzNTUxZDEzMDEwMWZmMDQwODMwMDYwMTAxZmYwMjAxMDAzMDA1MDYwMzJiNjU3MDAzNDEwMGVhNzJlOTY3MGY5OTFjODdlZDVlMmMxZGY3YzgyZWNlN2VjMjAxMGM1NzY1NGJmYWU4Y2Q1ZmE5NzMzNmYyNTViMzRkN2FjNzQzOTk5NThkYWQwY2U0NDU2ZDcwYjAzOWMyYzIzMmU0YjVhZDljZTNjYzRhMWZhMTljNzA1MTA0In0=",
    ),
  );

  @override
  Future<List<RevocableClient>> listClients() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => <RevocableClient>[
      const RevocableClient(
        createdAt: 1777939200000,
        expiresAt: null,
        label: "bitcoinrouter.ai",
        pubkey:
            "d6f34a82bf64b68a28b2f0934d715271580afebc29a4b37bfd355999705f43ff",
        scopes: [Scope.full],
        permissions: [],
        effectivePermissions: [],
        budget: BudgetInfo(
          limit: BitcoinOrFiat.fiat(amount: "20", currency: "USD"),
          reset: BudgetResetInfo(
            interval: BudgetResetInterval.monthly,
            intervalCount: 1,
            utcOffsetMins: 0,
            nextReset: 1780272000000,
          ),
          spendable: BitcoinOrFiat.fiat(amount: "12.75", currency: "USD"),
        ),
      ),
      const RevocableClient(
        createdAt: 1775952000000,
        expiresAt: 1807488000000,
        label: null,
        pubkey:
            "90cdb0fa319acd1b5cbf79c027fbadeafbaed593c3b0d81c88e0746fe0dc2016",
        scopes: [Scope.readInfo, Scope.readPayments],
        permissions: [],
        effectivePermissions: [],
        budget: null,
      ),
    ],
  );

  @override
  Future<void> revokeClient({required RevokeClientRequest req}) =>
      Future.delayed(const Duration(milliseconds: 1000), () => {});

  @override
  Future<String?> respondCredentialRequest({
    required String connectionString,
    required CredentialDecision decision,
  }) => Future.delayed(const Duration(milliseconds: 1000), () => null);

  @override
  Future<void> approveLnurlAuth({required LnurlAuthRequest request}) =>
      Future.delayed(const Duration(milliseconds: 1000));

  @override
  Future<BestPaymentUriMethods> resolveBest({
    required Network network,
    required String uriStr,
  }) => Future.delayed(const Duration(milliseconds: 1000), () {
    if (uriStr.startsWith("https://lexe.app/connect")) {
      return BestPaymentUriMethods(
        authMethod: AuthMethod_LexeConnect(defaultCredentialRequest),
      );
    }

    if (uriStr == "bip353@lexe.app") {
      return BestPaymentUriMethods(
        paymentMethod: PaymentMethod_Offer(defaultOffer),
        claimMethod: null,
      );
    }

    if (uriStr == "lnurl@lexe.app") {
      return BestPaymentUriMethods(
        paymentMethod: PaymentMethod_LnurlPay(
          LnurlPay(payRequest: defaultLnurlPayRequest, lnurl: defaultLnurl),
        ),
        claimMethod: null,
      );
    }

    if (uriStr.startsWith("keyauth")) {
      return BestPaymentUriMethods(
        authMethod: AuthMethod_LnurlAuth(defaultLnurlAuthRequest),
      );
    }

    if (uriStr.startsWith("lnurlw")) {
      return BestPaymentUriMethods(
        paymentMethod: PaymentMethod_LnurlPay(
          LnurlPay(payRequest: defaultLnurlPayRequest, lnurl: defaultLnurl),
        ),
        claimMethod: ClaimMethod_LnurlWithdraw(
          httpUrl:
              "https://send.laisee.org/withdraw/api/v1/lnurl/5AXKHMxBFNqFseJFFNSTye",
          withdrawRequest: defaultLnurlWithdrawRequest,
        ),
      );
    }

    if (uriStr.startsWith("lnurl")) {
      return BestPaymentUriMethods(
        paymentMethod: PaymentMethod_LnurlPay(
          LnurlPay(payRequest: defaultLnurlPayRequest, lnurl: defaultLnurl),
        ),
        claimMethod: null,
      );
    }

    if (uriStr.startsWith("lno")) {
      return BestPaymentUriMethods(
        paymentMethod: PaymentMethod_Offer(defaultOffer),
        claimMethod: null,
      );
    }

    if (uriStr.startsWith("ln")) {
      final now = DateTime.now();
      final createdAt = now.millisecondsSinceEpoch;
      final expiresAt = now.add(Duration(seconds: 3600)).millisecondsSinceEpoch;

      final dummy = dummyLnInvoiceInboundPendingToComplete.invoice!;
      final invoiceMethod = PaymentMethod_Invoice(
        Invoice(
          string: dummy.string,
          createdAt: createdAt,
          expiresAt: expiresAt,
          amountSats: 4670,
          description: "pour-over coffee",
          payeePubkey: dummy.payeePubkey,
        ),
      );

      return BestPaymentUriMethods(
        paymentMethod: invoiceMethod,
        claimMethod: null,
      );
    }

    return BestPaymentUriMethods(
      paymentMethod: PaymentMethod_Onchain(defaultOnchainPayment),
      claimMethod: null,
    );
  });

  @override
  Future<Invoice> resolveLnurlPayRequest({
    required LnurlPayRequest req,
    required int amountMsats,
    String? comment,
  }) => Future.delayed(const Duration(milliseconds: 1000), () {
    final now = DateTime.now();
    final createdAt = now.millisecondsSinceEpoch;
    final expiresAt = now.add(Duration(seconds: 3600)).millisecondsSinceEpoch;

    final dummy = dummyLnInvoiceInboundPendingToComplete.invoice!;

    return Invoice(
      string: dummy.string,
      createdAt: createdAt,
      expiresAt: expiresAt,
      amountSats: amountMsats,
      description: comment ?? "pour-over coffee",
      payeePubkey: dummy.payeePubkey,
    );
  });

  @override
  Future<GetHumanBitcoinAddressResponse> getHumanBitcoinAddress() =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => GetHumanBitcoinAddressResponse(
          humanBitcoinAddress: "₿user@lexe.app",
          lightningAddress: "user@lexe.app",
          offer: defaultOffer,
          updatable: true,
        ),
      );

  @override
  Future<GetHumanBitcoinAddressResponse> updateHumanBitcoinAddress({
    required Username username,
  }) => Future.delayed(
    const Duration(milliseconds: 1500),
    () => GetHumanBitcoinAddressResponse(
      humanBitcoinAddress: "₿${username.field0}@lexe.app",
      lightningAddress: "${username.field0}@lexe.app",
      offer: defaultOffer,
      updatable: true,
    ),
  );
}

/// An [AppHandle] that usually errors first.
class MockAppHandleErr extends MockAppHandle {
  MockAppHandleErr({
    required super.balance,
    required super.payments,
    required super.channels,
  });

  @override
  Future<UserSettings> getUserSettings() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to get user settings",
    ).toFfi(),
  );

  @override
  Future<BackupInfo> backupInfo() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => BackupInfo(gdriveStatus: GDriveStatus.error("")),
  );

  @override
  Future<OnchainDescriptorsInfo> onchainDescriptors() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to get wallet descriptors",
    ).toFfi(),
  );

  @override
  Future<void> setupGdrive({
    required GDriveSignupCredentials gdriveSignupCredentials,
  }) {
    return Future.delayed(
      const Duration(milliseconds: 1000),
      () => throw const FfiError(
        "[106=Command] Failed to set up Google Drive backup",
      ).toFfi(),
    );
  }

  @override
  Future<CreateInvoiceResponse> createInvoice({
    required CreateInvoiceRequest req,
  }) {
    return Future.delayed(
      const Duration(milliseconds: 1000),
      () => throw const FfiError(
        "[106=Command] Failed to register new payment",
      ).toFfi(),
    );
  }

  @override
  Future<PayInvoiceResponse> payInvoice({
    required PayInvoiceRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Already tried to pay this invoice: Error handling new payment: Payment already exists: finalized",
    ).toFfi(),
  );

  @override
  Future<PayOnchainPreflightResponse> payOnchainPreflight({
    required PayOnchainPreflightRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to build onchain send tx: Insufficient funds: 433 sat available of 16546 sat needed",
    ).toFfi(),
  );

  @override
  Future<OpenChannelPreflightResponse> openChannelPreflight({
    required OpenChannelPreflightRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Channel value is below limit 5000 sats",
    ).toFfi(),
  );

  @override
  Future<OpenChannelResponse> openChannel({required OpenChannelRequest req}) =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => throw const FfiError(
          "[106=Command] Waiting for channel close event: deadline has elapsed",
        ).toFfi(),
      );

  @override
  Future<CloseChannelPreflightResponse> closeChannelPreflight({
    required CloseChannelRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError("[106=Command] No channel with this id").toFfi(),
  );

  @override
  Future<void> closeChannel({required CloseChannelRequest req}) =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => throw const FfiError(
          "[106=Command] Waiting for channel close event: deadline has elapsed",
        ).toFfi(),
      );

  @override
  Future<CreateClientResponse> createClient({
    required CreateClientRequest req,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to create client: label is too long",
    ).toFfi(),
  );

  @override
  Future<String?> respondCredentialRequest({
    required String connectionString,
    required CredentialDecision decision,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to create credential: Unknown scope: fly",
    ).toFfi(),
  );

  @override
  Future<void> approveLnurlAuth({required LnurlAuthRequest request}) =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => throw const FfiError(
          "LNURL-auth failed: Invalid signature",
        ).toFfi(),
      );

  @override
  Future<List<RevocableClient>> listClients() => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError("[106=Command] Failed to list clients").toFfi(),
  );

  @override
  Future<void> revokeClient({required RevokeClientRequest req}) =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => throw const FfiError(
          "[106=Command] Failed to revoke client",
        ).toFfi(),
      );

  @override
  Future<BestPaymentUriMethods> resolveBest({
    required Network network,
    required String uriStr,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to resolve payment URI",
    ).toFfi(),
  );

  @override
  Future<Invoice> resolveLnurlPayRequest({
    required LnurlPayRequest req,
    required int amountMsats,
    String? comment,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => throw const FfiError(
      "[106=Command] Failed to resolve LNURL-pay request",
    ).toFfi(),
  );

  @override
  Future<GetHumanBitcoinAddressResponse> getHumanBitcoinAddress() =>
      Future.delayed(
        const Duration(milliseconds: 1000),
        () => throw const FfiError(
          "[106=Command] Failed to get Human Bitcoin Address",
        ).toFfi(),
      );

  @override
  Future<GetHumanBitcoinAddressResponse> updateHumanBitcoinAddress({
    required Username username,
  }) => Future.delayed(
    const Duration(milliseconds: 1500),
    () => throw const FfiError(
      "[106=Command] Failed to update Human Bitcoin Address",
    ).toFfi(),
  );
}

/// `AppHandle` used for screenshots.
///
/// * Mocked API requests should resolve immediately
/// * TODO(phlip9): easily configure language and localization
class MockAppHandleScreenshots extends MockAppHandle {
  MockAppHandleScreenshots()
    : super(
        balance: balanceAppStoreWallet,
        payments: appStoreWalletPayments(),
        channels: [dummyChannelAppStoreWallet],
      );

  @override
  Future<void> provision() => Future.value();

  @override
  Future<PaymentSyncSummary> syncPayments() => Future.value(
    PaymentSyncSummary(
      latestUpdatedIndex: this.latestUpdatedIndex(),
      numNew: 0,
      numUpdated: 0,
    ),
  );

  @override
  Future<FiatRates> fiatRates() => Future.value(
    const FiatRates(
      timestampMs: 1740441600000,
      rates: [
        FiatRate(fiat: "USD", rate: 65099.69 /* USD/BTC */),
        FiatRate(
          fiat: "EUR",
          rate: 65099.69 /* USD/BTC */ * 0.9559 /* EUR/USD */,
        ),
      ],
    ),
  );

  @override
  Future<NodeInfo> nodeInfo() => Future.value(
    const NodeInfo(
      nodePk:
          "024de9a91aaf32588a7b0bb97ba7fad3db22fcfe62a52bc2b2d389c5fa9d946e1b",
      version: "0.9.1",
      measurement:
          "1d97c2c837b09ec7b0e0b26cb6fa9a211be84c8fdb53299cc9ee8884c7a25ac1",
      balance: balanceAppStoreWallet,
    ),
  );

  @override
  Future<CreateInvoiceResponse> createInvoice({
    required CreateInvoiceRequest req,
  }) {
    final now = DateTime.now();
    final createdAt = now.millisecondsSinceEpoch;
    final expiresAt = now
        .add(Duration(seconds: req.expirySecs))
        .millisecondsSinceEpoch;

    final dummy = dummyLnInvoiceInboundPendingToComplete.invoice!;

    return Future.value(
      CreateInvoiceResponse(
        invoice: Invoice(
          string: dummy.string,
          createdAt: createdAt,
          expiresAt: expiresAt,
          amountSats: 4670,
          description: "pour-over coffee",
          payeePubkey: dummy.payeePubkey,
        ),
      ),
    );
  }

  @override
  Future<CreateOfferResponse> createOffer({
    required CreateOfferRequest req,
  }) => Future.value(
    CreateOfferResponse(
      offer: Offer(
        string:
            "lno1zrxq8pjw7qjlm68mtp7e3yvxee4y5xrgjhhyf2fxhlphpckrvevh50u0qdp2nyl5lh362fu4r6ycw59tul97ptq57j9mhusk4dyqed0nytnzyqsz0qduahca4eryls267a72a4rtcnk4p6ululyvg7a7pdczg8ha8e6qqval7cremj65ut2k087xdhay6qvv0dtljppyd80zyj68f748jt569nutyznpf9qms39a06ecl0tw9w6ky9xpqd4k7hl4phttq9lkdrhjffv08tc04yxf4pfexypwt0e8zlmdeuf4qqqsdt4qevd84nlmks62nzzz9swwpu",
        expiresAt: null,
        minAmountSats: 600,
        description: "Pour-over coffee",
      ),
    ),
  );

  @override
  Future<String> getNextUnusedAddress() =>
      Future.value("bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl");
}

class MockSettingsDb extends SettingsDb {
  MockSettingsDb({this.showSplitBalances, this.walletFundingState})
    : super(inner: MockSettingsDbRs());

  final bool? showSplitBalances;
  final WalletFundingState? walletFundingState;

  @override
  Settings read() => Settings(
    onboardingStatus: this.walletFundingState != null
        ? OnboardingStatus(walletFundingState: this.walletFundingState!)
        : null,
    showSplitBalances: this.showSplitBalances,
  );

  @override
  void reset() {}

  @override
  void update({required Settings update}) {}
}

/// Mock settings DB with `hasSeenReceiveHint: true`.
class MockSettingsDbWithSeenHint extends SettingsDb {
  MockSettingsDbWithSeenHint() : super(inner: MockSettingsDbRs());

  @override
  Settings read() => const Settings(
    onboardingStatus: OnboardingStatus(
      hasSeenReceiveHint: true,
      walletFundingState: WalletFundingState.funded,
    ),
  );

  @override
  void reset() {}

  @override
  void update({required Settings update}) {}
}

// A fake `RustOpaque<SettingsDbRs>`
class MockSettingsDbRs extends WritebackDbRsSettingsRs {
  MockSettingsDbRs();

  @override
  void dispose() {}

  @override
  bool get isDisposed => false;
}

class MockAppDataDb extends AppDataDb {
  MockAppDataDb() : super(inner: MockAppDataDbRs());

  @override
  AppData read() =>
      const AppData(humanBitcoinAddress: null, preferredFiatCurrency: "USD");

  @override
  void reset() {}

  @override
  void update({required AppData update}) {}
}

// A fake `RustOpaque<WritebackDb<AppDataRs>>`
class MockAppDataDbRs extends WritebackDbRsAppDataRs {
  MockAppDataDbRs();

  @override
  void dispose() {}

  @override
  bool get isDisposed => false;
}

class MockSignupApi implements SignupApi {
  const MockSignupApi({required this.app});

  final AppHandle app;

  @override
  Future<FfiResult<AppHandle>> signup({
    required Config config,
    required RootSeed rootSeed,
    required GDriveSignupCredentials? gdriveSignupCreds,
    required String? partner,
  }) => Future.delayed(const Duration(milliseconds: 2000), () => Ok(this.app));
}

class MockSignupApiErr implements SignupApi {
  const MockSignupApiErr();

  @override
  Future<FfiResult<AppHandle>> signup({
    required Config config,
    required RootSeed rootSeed,
    required GDriveSignupCredentials? gdriveSignupCreds,
    required String? partner,
  }) => Future.delayed(
    const Duration(milliseconds: 1000),
    () => const Err(FfiError("[Connect=10] Could not connect")),
  );
}

class MockRestoreApi implements RestoreApi {
  const MockRestoreApi({required this.app});

  final AppHandle app;

  @override
  Future<FfiResult<AppHandle>> restore({
    required Config config,
    String? googleAuthCode,
    required RootSeed rootSeed,
  }) => Future.delayed(const Duration(milliseconds: 2000), () => Ok(this.app));
}

class MockRestoreApiErr implements RestoreApi {
  const MockRestoreApiErr();

  @override
  Future<FfiResult<AppHandle>> restore({
    required Config config,
    String? googleAuthCode,
    required RootSeed rootSeed,
  }) => Future.delayed(
    const Duration(milliseconds: 2000),
    () => const Err(FfiError("[Connect=10] Could not connect")),
  );
}

class MockRootSeedStore implements RootSeedStore {
  const MockRootSeedStore({required this.rootSeed});

  final RootSeed rootSeed;

  @override
  RootSeed? readRootSeed() => this.rootSeed;
}

//
// Dummy balance data
//

const Balance balanceDefault = Balance(
  lightningSats: 547864,
  lightningUsableSats: 547864,
  lightningMaxSendableSats: 547864 - 2300,
  onchainSats: 84856,
  totalSats: 547864 + 84856,
);

const Balance balanceZero = Balance(
  totalSats: 0,
  lightningSats: 0,
  lightningUsableSats: 0,
  lightningMaxSendableSats: 0,
  onchainSats: 0,
);

const Balance balanceOnchainOnly = Balance(
  totalSats: 80000,
  lightningSats: 0,
  lightningUsableSats: 0,
  lightningMaxSendableSats: 0,
  onchainSats: 80000,
);

/// Balance after opening a channel from [balanceOnchainOnly].
/// 80,000 sats moved to lightning, 123 sat miner fee paid.
const Balance balanceOneChannel = Balance(
  totalSats: 80000 - 123,
  lightningSats: 80000 - 123,
  lightningUsableSats: 80000 - 123 - 1000,
  lightningMaxSendableSats: 80000 - 123 - 1000 - 1198,
  onchainSats: 0,
);

/// Balance after receiving 60k sats via Lightning.
const Balance balanceLightningOnly = Balance(
  totalSats: 60000,
  lightningSats: 60000,
  lightningUsableSats: 60000 - 1000,
  lightningMaxSendableSats: 60000 - 1000 - 1198,
  onchainSats: 0,
);

const UserSettings userSettingsDefault = UserSettings(
  autoWithdrawPaused: false,
  preferredFiatCurrency: "USD",
);

const UserSettings userSettingsAutoWithdraw = UserSettings(
  autoWithdrawAddress: "bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl",
  autoWithdrawPaused: false,
  autoWithdrawThresholdSats: 1000000,
  preferredFiatCurrency: "USD",
);

// App store screenshot wallet amounts.
const int appStoreWalletInitialLexeDepositSats = 250000;
const int appStoreWalletSavingsTopUpSats = 158300;
const int appStoreWalletStackerNewsSendSats = 4200;
const int appStoreWalletLunchAtCeciliasReceiveSats = 12000;
const int appStoreWalletLightningSats =
    appStoreWalletInitialLexeDepositSats -
    appStoreWalletStackerNewsSendSats +
    appStoreWalletLunchAtCeciliasReceiveSats;

const Balance balanceAppStoreWallet = Balance(
  totalSats: appStoreWalletLightningSats + appStoreWalletSavingsTopUpSats,
  lightningSats: appStoreWalletLightningSats,
  lightningUsableSats: appStoreWalletLightningSats - 1000,
  lightningMaxSendableSats: appStoreWalletLightningSats - 1000 - 1198,
  onchainSats: appStoreWalletSavingsTopUpSats,
);

String _paymentIndex({required int createdAtMs, required String id}) =>
    "${createdAtMs.toString().padLeft(19, "0")}-$id";

/// Completed payments for the app store wallet screenshot, summing to
/// [balanceAppStoreWallet].
///
/// Generated from `now` so their relative timestamps are always <8h old.
List<Payment> appStoreWalletPayments({DateTime? now}) {
  final now2 = now ?? DateTime.now();
  final depositCreatedAt = now2
      .subtract(const Duration(hours: 7, minutes: 20))
      .millisecondsSinceEpoch;
  final savingsCreatedAt = now2
      .subtract(const Duration(hours: 5, minutes: 15))
      .millisecondsSinceEpoch;
  final stackerNewsCreatedAt = now2
      .subtract(const Duration(hours: 3, minutes: 45))
      .millisecondsSinceEpoch;
  final lunchCreatedAt = now2
      .subtract(const Duration(hours: 1, minutes: 10))
      .millisecondsSinceEpoch;

  const savingsTxid =
      "7e5842f0d961400557c1ab21892fe11dc9a99b48f6624baa37db432934c50444";
  final inboundTemplate = dummyInvoiceInboundCompleted03.invoice!;
  final outboundTemplate = dummyInvoiceOutboundCompleted01.invoice!;

  return <Payment>[
    Payment(
      index: PaymentCreatedIndex(
        field0: _paymentIndex(
          createdAtMs: depositCreatedAt,
          id: "ln_0d5af6a9ec1d95ff0b0ea1275a1be7296c5848a2e4b77aca37318e32fc244111",
        ),
      ),
      kind: PaymentKind_Invoice(),
      direction: PaymentDirection.inbound,
      invoice: Invoice(
        string: inboundTemplate.string,
        description: "Initial Lexe deposit",
        createdAt: depositCreatedAt,
        expiresAt: depositCreatedAt + const Duration(hours: 1).inMilliseconds,
        amountSats: appStoreWalletInitialLexeDepositSats,
        payeePubkey: inboundTemplate.payeePubkey,
      ),
      amountSats: appStoreWalletInitialLexeDepositSats,
      feesSats: 0,
      amountMsats: appStoreWalletInitialLexeDepositSats * 1000,
      feesMsats: 0,
      status: PaymentStatus.completed,
      statusStr: "completed",
      personalNote: "Initial Lexe deposit",
      createdAt: depositCreatedAt,
      updatedAt: depositCreatedAt + const Duration(minutes: 2).inMilliseconds,
      finalizedAt: depositCreatedAt + const Duration(minutes: 2).inMilliseconds,
      replacement: null,
    ),
    Payment(
      index: PaymentCreatedIndex(
        field0: _paymentIndex(
          createdAtMs: savingsCreatedAt,
          id: "or_$savingsTxid",
        ),
      ),
      kind: PaymentKind_Onchain(),
      direction: PaymentDirection.inbound,
      txid: savingsTxid,
      amountSats: appStoreWalletSavingsTopUpSats,
      feesSats: 0,
      amountMsats: appStoreWalletSavingsTopUpSats * 1000,
      feesMsats: 0,
      status: PaymentStatus.completed,
      statusStr: "fully confirmed (6+ confirmations)",
      personalNote: "Savings top-up",
      createdAt: savingsCreatedAt,
      updatedAt: savingsCreatedAt + const Duration(minutes: 40).inMilliseconds,
      finalizedAt:
          savingsCreatedAt + const Duration(minutes: 40).inMilliseconds,
      replacement: null,
    ),
    Payment(
      index: PaymentCreatedIndex(
        field0: _paymentIndex(
          createdAtMs: stackerNewsCreatedAt,
          id: "ln_267bc8fcc8a0db2cb143cf77c17f48f99c9ecde7d1044c3a5703226224e00222",
        ),
      ),
      kind: PaymentKind_Invoice(),
      direction: PaymentDirection.outbound,
      invoice: Invoice(
        string: outboundTemplate.string,
        description: "stacker.news",
        createdAt: stackerNewsCreatedAt,
        expiresAt:
            stackerNewsCreatedAt + const Duration(hours: 1).inMilliseconds,
        amountSats: appStoreWalletStackerNewsSendSats,
        payeePubkey: outboundTemplate.payeePubkey,
      ),
      amountSats: appStoreWalletStackerNewsSendSats,
      feesSats: 0,
      amountMsats: appStoreWalletStackerNewsSendSats * 1000,
      feesMsats: 0,
      status: PaymentStatus.completed,
      statusStr: "completed",
      personalNote: "stacker.news",
      createdAt: stackerNewsCreatedAt,
      updatedAt:
          stackerNewsCreatedAt + const Duration(minutes: 2).inMilliseconds,
      finalizedAt:
          stackerNewsCreatedAt + const Duration(minutes: 2).inMilliseconds,
    ),
    Payment(
      index: PaymentCreatedIndex(
        field0: _paymentIndex(
          createdAtMs: lunchCreatedAt,
          id: "ln_ec58d122968e3a12fc6d280defb455572f6f0fa5f0e8a80a62c3da18d7a4f333",
        ),
      ),
      kind: PaymentKind_Invoice(),
      direction: PaymentDirection.inbound,
      invoice: Invoice(
        string: inboundTemplate.string,
        description: "Lunch at Cecilia's",
        createdAt: lunchCreatedAt,
        expiresAt: lunchCreatedAt + const Duration(hours: 1).inMilliseconds,
        amountSats: appStoreWalletLunchAtCeciliasReceiveSats,
        payeePubkey: inboundTemplate.payeePubkey,
      ),
      amountSats: appStoreWalletLunchAtCeciliasReceiveSats,
      feesSats: 0,
      amountMsats: appStoreWalletLunchAtCeciliasReceiveSats * 1000,
      feesMsats: 0,
      status: PaymentStatus.completed,
      statusStr: "completed",
      personalNote: "Lunch at Cecilia's",
      createdAt: lunchCreatedAt,
      updatedAt: lunchCreatedAt + const Duration(minutes: 2).inMilliseconds,
      finalizedAt: lunchCreatedAt + const Duration(minutes: 2).inMilliseconds,
    ),
  ].sortedBy((payment) => payment.index.field0);
}

MockAppHandle appStoreWalletMockApp({DateTime? now}) => MockAppHandle(
  balance: balanceAppStoreWallet,
  payments: appStoreWalletPayments(now: now),
  channels: [dummyChannelAppStoreWallet],
);

//
// Dummy payments data
//

const Payment dummyOnchainInboundPending01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001687309696000-or_238eb9f1b1db5e39877da642126783e2d6a043e047bbbe8872df3e7fdc3dca68",
  ),
  kind: PaymentKind_Onchain(),
  direction: PaymentDirection.inbound,
  txid: "238eb9f1b1db5e39877da642126783e2d6a043e047bbbe8872df3e7fdc3dca68",
  amountSats: 55000,
  feesSats: 0,
  amountMsats: 55000 * 1000,
  feesMsats: 0,
  status: PaymentStatus.pending,
  statusStr: "partially confirmed (1-5 confirmations)",
  personalNote: "On-chain top up",
  createdAt: 1687309696000,
  updatedAt: 1687309696000,
  finalizedAt: null,
  replacement: null,
);

const Payment dummyOnchainInboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001670090492000-or_551df4ef3b67b3f2ca53f3e668eb73c2a9b3a77dea84b340fd2407ec5542aa66",
  ),
  kind: PaymentKind_Onchain(),
  direction: PaymentDirection.inbound,
  txid: "551df4ef3b67b3f2ca53f3e668eb73c2a9b3a77dea84b340fd2407ec5542aa66",
  amountSats: 80000,
  feesSats: 0,
  amountMsats: 80000 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "fully confirmed (6+ confirmations)",
  personalNote: "Initial deposit to Lexe",
  createdAt: 1670090492000,
  updatedAt: 1670090502000,
  finalizedAt: 1670090502000,
  replacement: null,
);

const Payment dummyOnchainInboundCompleted02 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001739386001000-or_70596383fb7dd5c578a5ef348ec77c5979a65ecb4b10bae0ce60e814c35f04f1",
  ),
  kind: PaymentKind_Onchain(),
  direction: PaymentDirection.inbound,
  txid: "70596383fb7dd5c578a5ef348ec77c5979a65ecb4b10bae0ce60e814c35f04f1",
  amountSats: 208505,
  feesSats: 0,
  amountMsats: 208505 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "fully confirmed (6+ confirmations)",
  personalNote: "Exchange → Lexe wallet",
  createdAt: 1739386001000,
  updatedAt: 1739386501000,
  finalizedAt: 1739386501000,
  replacement: null,
);

const Payment dummyExclusiveAddressInboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001739486001000-or_948361e207017d2ecb7301e6c15d2fe4658284412b85cb35fef7175e18164bc0",
  ),
  kind: PaymentKind_ExclusiveAddress(),
  direction: PaymentDirection.inbound,
  txid: "948361e207017d2ecb7301e6c15d2fe4658284412b85cb35fef7175e18164bc0",
  amountSats: 125000,
  feesSats: 0,
  amountMsats: 125000 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "fully confirmed (6+ confirmations)",
  personalNote: "Order #1042",
  createdAt: 1739486001000,
  updatedAt: 1739486501000,
  finalizedAt: 1739486501000,
  replacement: null,
);

const Payment dummyOnchainOutboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001687385080000-os_238eb9f1b1db5e39877da642126783e2d6a043e047bbbe8872df3e7fdc3dca68",
  ),
  kind: PaymentKind_Onchain(),
  direction: PaymentDirection.outbound,
  txid: "0a882813f2bb937a45f18568ff0d09d83d437558e85e369629226d0f7405c52e",
  amountSats: 77000,
  feesSats: 2881,
  amountMsats: 77000 * 1000,
  feesMsats: 2881 * 1000,
  status: PaymentStatus.completed,
  statusStr: "fully confirmed (6+ confirmations)",
  personalNote: "Funding exchange",
  createdAt: 1687385080000,
  updatedAt: 1687385380000,
  finalizedAt: 1687385380000,
);

const Payment dummyAutoWithdrawOnchainOutboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001687485080000-os_5c1f04a7e2b98d3361f0a4c8b27e9d15f3a6c0b8e41d7f92a53c86b0e1f4d279",
  ),
  kind: PaymentKind_AutoWithdrawOnchain(),
  direction: PaymentDirection.outbound,
  txid: "7d2e91b4c08f35a6e1d4b7c92f05a83e6b1c4d07f92e8a35b6c10d4e7f29a3b1",
  amountSats: 412000,
  feesSats: 1530,
  amountMsats: 412000 * 1000,
  feesMsats: 1530 * 1000,
  status: PaymentStatus.completed,
  statusStr: "fully confirmed (6+ confirmations)",
  personalNote: "Auto-withdrawal",
  createdAt: 1687485080000,
  updatedAt: 1687485380000,
  finalizedAt: 1687485380000,
);

const Payment dummyOnchainOutboundFailed01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001671818392000-os_46e52089b60b00de067c84ce58d34a75ffd71a106f720855bc099f20da11700c",
  ),
  kind: PaymentKind_Onchain(),
  direction: PaymentDirection.outbound,
  txid: "e9e3db092c9b4f94d1c603dd503a0f9bb95f9369897a25aafef2960053f8ccab",
  amountSats: 95000000,
  feesSats: 5433,
  amountMsats: 95000000 * 1000,
  feesMsats: 5433 * 1000,
  status: PaymentStatus.failed,
  statusStr: "dropped from mempool",
  personalNote: "Sweep from Muun",
  createdAt: 1671818392000,
  updatedAt: 1671918392000,
  finalizedAt: 1671918392000,
  replacement: null,
);

const Payment dummySpontaneousOutboundPending01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001686938392000-ln_6973b3c58738403ceb3fccec470365a44361f34f4c2664ccae04f0f39fe71dc0",
  ),
  kind: PaymentKind_Spontaneous(),
  direction: PaymentDirection.outbound,
  amountSats: 123456,
  feesSats: 123456 * 5 ~/ 1000,
  amountMsats: 123456 * 1000,
  feesMsats: 123456 * 5,
  status: PaymentStatus.pending,
  statusStr: "pending",
  personalNote: "😎⚡️🚀😩",
  createdAt: 1686938392000,
  updatedAt: 1686938392000,
);

const Payment dummyInvoiceOutboundPending01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001686744442000-ln_6973b3c58738403ceb3fccec470365a44361f34f4c2664ccae04f0f39fe71dc0",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.outbound,
  invoice: Invoice(
    string:
        "lnbcrt30000n1pjgld4pxq8pjglhd3pp5h038tqal0m3xjwrmht2gcj8u4cgwg9fh6d0ynv2ds8x8xph5sm9ssp5d4jx76ttd4ek76tnv3hkv6tpdfekgenvdfkx76t2wdskg6nxda5s9qrsgqdp4wdhk6efqdehhgefqw35x2grfdemx76trv5sxxun9v96x7u3qwdjhgcqpcnp4qgywe59xssrqj004k24477svqtgynw4am39hz06hk4dlu4l0ssk8w2rpkgvpsusjrwde5qym0t9g42px0dahyh7jz9lvn5umk9gzqxtc8r0rdplu9psdewwqnw6t7uvdqtvn6heqfgxvn9a76kkl760cy4rqpewlfe6",
    description: "Coffee in El Salvador",
    createdAt: 1686743442000,
    expiresAt: 1686745442000,
    amountSats: 3000,
    payeePubkey:
        "03fedbc6adf1a7175389d26b2896d10ef00fa71c81ba085a7c8cd34b6a4e0f7556",
  ),
  amountSats: 3000,
  feesSats: 3000 * 5 ~/ 1000,
  amountMsats: 3000 * 1000,
  feesMsats: 3000 * 5,
  status: PaymentStatus.pending,
  statusStr: "pending",
  personalNote: null,
  createdAt: 1686744442000,
  updatedAt: 1686744442000,
);

/// Completed outbound invoice payment (3000 sats "Coffee in El Salvador").
const Payment dummyInvoiceOutboundCompleted02 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001686744442000-ln_6973b3c58738403ceb3fccec470365a44361f34f4c2664ccae04f0f39fe71dc1",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.outbound,
  invoice: Invoice(
    string:
        "lnbcrt30000n1pjgld4pxq8pjglhd3pp5h038tqal0m3xjwrmht2gcj8u4cgwg9fh6d0ynv2ds8x8xph5sm9ssp5d4jx76ttd4ek76tnv3hkv6tpdfekgenvdfkx76t2wdskg6nxda5s9qrsgqdp4wdhk6efqdehhgefqw35x2grfdemx76trv5sxxun9v96x7u3qwdjhgcqpcnp4qgywe59xssrqj004k24477svqtgynw4am39hz06hk4dlu4l0ssk8w2rpkgvpsusjrwde5qym0t9g42px0dahyh7jz9lvn5umk9gzqxtc8r0rdplu9psdewwqnw6t7uvdqtvn6heqfgxvn9a76kkl760cy4rqpewlfe6",
    description: "Coffee in El Salvador",
    createdAt: 1686743442000,
    expiresAt: 1686745442000,
    amountSats: 3000,
    payeePubkey:
        "03fedbc6adf1a7175389d26b2896d10ef00fa71c81ba085a7c8cd34b6a4e0f7556",
  ),
  amountSats: 3000,
  feesSats: 3000 * 5 ~/ 1000,
  amountMsats: 3000 * 1000,
  feesMsats: 3000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: null,
  createdAt: 1686744442000,
  updatedAt: 1686744445000,
  finalizedAt: 1686744445000,
);

/// LN invoice inbound payment that starts pending and completes.
const Payment dummyLnInvoiceInboundPendingToComplete = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001687140003000-ln_bbe27583bf7ee269387bbad48c48fcae10e41537d35e49b14d81cc7306f486cb",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt4693500n1pjgld4pxq8pjglhd3pp5h038tqal0m3xjwrmht2gcj8u4cgwg9fh6d0ynv2ds8x8xph5sm9ssp5d4jx76ttd4ek76tnv3hkv6tpdfekgenvdfkx76t2wdskg6nxda5s9qrsgqdp4wdhk6efqdehhgefqw35x2grfdemx76trv5sxxun9v96x7u3qwdjhgcqpcnp4qgywe59xssrqj004k24477svqtgynw4am39hz06hk4dlu4l0ssk8w2rpkgvpsusjrwde5qym0t9g42px0dahyh7jz9lvn5umk9gzqxtc8r0rdplu9psdewwqnw6t7uvdqtvn6heqfgxvn9a76kkl760cy4rqpewlfe6",
    description: "some note the invoice creator set",
    createdAt: 1687140001000,
    expiresAt: 1687150001000,
    amountSats: 471700,
    payeePubkey:
        "772c84ef57fe5bb5573f714bdcbdba49d0020c7a5fabb2f53d090684a6d0ec082ee2f633d8398b2dd0bade4b2fd2fc78ec881b1296e4834b48c0e73c9edbc774",
  ),
  amountSats: 471700 * 995 ~/ 1000,
  feesSats: 471700 * 5 ~/ 1000,
  amountMsats: 471700 * 995,
  feesMsats: 471700 * 5,
  status: PaymentStatus.pending,
  statusStr: "claiming",
  personalNote:
      "To be, or not to be, that is the question: Whether 'tis nobler in the mind to suffer The slings and arrows of outrageous fortune, Or to take arms against a sea of troubles And by opposing end them.",
  createdAt: 1687140003000,
  updatedAt: 1687140003000,
);

// Junk payment
const Payment dummyInvoiceInboundPending02 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001714432815000-ln_c6e5e46c59267114f91d64df0e069b0dae176f9a134656820bba1e6164318980",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt1pnrq2e0xq8pnrqvaepp5cmj7gmzeyec3f7gavn0sup5mpkhpwmu6zdr9dqsthg0xzep33xqqsp5dfhkjumxv3hkj6npwdhkgenfdfshxmmfv3nx5mmfwdskg6nxda5s9qrsgqdqqcqpcnp4qwla7nx7p5e5nau5k2hh2gxf736rhw0naslthr3jmyu5jqk8gjx7v62qr2p6rh6v38kclflj2yk5x90jsshpe77tjzngc4enn2muxwhu54haacvyef60y5xz2xslezykrvfqlj9yfe4d0tdjrdtx44jusr8sqtehvp3",
    description: null,
    createdAt: 1714432815000,
    expiresAt: 1714435001000,
    amountSats: null,
    payeePubkey:
        "e68d44c7024939d9328ebb3eecf3b93b74f4c92075afb294f749330dde4cdfbfe5a75ff4cbb752a40e1c4947255d2a9c0ae88c826b5f47d6d660ce9b7c6ebca1",
  ),
  amountSats: null,
  feesSats: 0,
  amountMsats: null,
  feesMsats: 0,
  status: PaymentStatus.pending,
  statusStr: "claiming",
  personalNote: null,
  createdAt: 1714432815000,
  updatedAt: 1714432815000,
);

const Payment dummyInvoiceInboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001687100002000-ln_801ffce9fbe74fecc7ec6fa72716d7de6167cc5607635062b24797b54f9ba4be",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r",
    createdAt: 1687100000000,
    expiresAt: 1687110000000,
    amountSats: 223466,
    description: "Direct deposit",
    payeePubkey:
        "28157d6ca3555a0a3275817d0832c535955b28b20a55f9596f6873434feebfd797d4b245397fab8f8f94dcdd32aac475d64893aa042f18b8d725e116082ae909",
  ),
  amountSats: 223466 * 995 ~/ 1000,
  feesSats: 223466 * 5 ~/ 1000,
  amountMsats: 223466 * 995,
  feesMsats: 223466 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: null,
  createdAt: 1687100002000,
  updatedAt: 1687100005000,
  finalizedAt: 1687100005000,
);

const Payment dummyInvoiceInboundCompleted02 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001739490952000-ln_4ca99b7534df3a98afb69757b770faffead8b0794e5d618fbbf9b4cfd1f157cf",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt154660n1pn6ap5xdqgf36kucmgpp5fj5ekaf5muaf3takjatmwu86ll4d3vrefewkrramlx6vl5032l8ssp50sn9getawgwsuzmlll5rfk0cqydw4hhdgct47k424f7r9s4pya9s9qyysgqcqpcxq8pn6aph2dzwjlq2vjtmducjrdgjpk6pvr23c7a3s4qrh4770a7qj00pph3vpurg0av8ps689pxt8exufuf45vd8mladjsky2rxtdqtwdpmdj38qp7k5cz7",
    createdAt: 1739490950000,
    expiresAt: 1739491050000,
    amountSats: 32466,
    description: "Lunch at Celia's",
    payeePubkey:
        "036d5a2631b3f1c25ef9a004973762b3c1af5fb892ad14b166e9573b93b83088926667d1c431271a8f06adf5510ac79763f0dfbf66904a449fd55aff60639905",
  ),
  amountSats: 32166 * 995 ~/ 1000,
  feesSats: 32166 * 5 ~/ 1000,
  amountMsats: 32166 * 995,
  feesMsats: 32166 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: "Lunch at Celia's",
  createdAt: 1739490952000,
  updatedAt: 1739490955000,
  finalizedAt: 1739490955000,
);

/// 60k sat Lightning inbound payment for lightning-only wallet demo.
const Payment dummyInvoiceInboundCompleted03 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001740000000000-ln_5ca99b7534df3a98afb69757b770faffead8b0794e5d618fbbf9b4cfd1f157d0",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt600000n1pn6ap5xdqgf36kucmgpp5fj5ekaf5muaf3takjatmwu86ll4d3vrefewkrramlx6vl5032l8ssp50sn9getawgwsuzmlll5rfk0cqydw4hhdgct47k424f7r9s4pya9s9qyysgqcqpcxq8pn6aph2dzwjlq2vjtmducjrdgjpk6pvr23c7a3s4qrh4770a7qj00pph3vpurg0av8ps689pxt8exufuf45vd8mladjsky2rxtdqtwdpmdj38qp7k5cz7",
    createdAt: 1740000000000,
    expiresAt: 1740001000000,
    amountSats: 60000,
    description: "Initial Lightning deposit",
    payeePubkey:
        "036d5a2631b3f1c25ef9a004973762b3c1af5fb892ad14b166e9573b93b83088926667d1c431271a8f06adf5510ac79763f0dfbf66904a449fd55aff60639905",
  ),
  amountSats: 60000 * 995 ~/ 1000,
  feesSats: 60000 * 5 ~/ 1000,
  amountMsats: 60000 * 995,
  feesMsats: 60000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: "Initial Lightning deposit",
  createdAt: 1740000000000,
  updatedAt: 1740000003000,
  finalizedAt: 1740000003000,
);

/// Lightning inbound payment; vaguely matches [defaultLnurlWithdrawRequest]
const Payment dummyInvoiceInboundCompleted04 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001740000000000-ln_5ca99b7534df3a98afb69757b770faffead8b0794e5d618fbbf9b4cfd1f157d0",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt600000n1pn6ap5xdqgf36kucmgpp5fj5ekaf5muaf3takjatmwu86ll4d3vrefewkrramlx6vl5032l8ssp50sn9getawgwsuzmlll5rfk0cqydw4hhdgct47k424f7r9s4pya9s9qyysgqcqpcxq8pn6aph2dzwjlq2vjtmducjrdgjpk6pvr23c7a3s4qrh4770a7qj00pph3vpurg0av8ps689pxt8exufuf45vd8mladjsky2rxtdqtwdpmdj38qp7k5cz7",
    createdAt: 1740000000000,
    expiresAt: 1740001000000,
    amountSats: 10,
    description: "Withdraw from Laisee.org",
    payeePubkey:
        "036d5a2631b3f1c25ef9a004973762b3c1af5fb892ad14b166e9573b93b83088926667d1c431271a8f06adf5510ac79763f0dfbf66904a449fd55aff60639905",
  ),
  amountSats: 10,
  feesSats: 0,
  amountMsats: 10 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: "",
  createdAt: 1740000000000,
  updatedAt: 1740000003000,
  finalizedAt: 1740000003000,
);

// Junk payment (failed)
const Payment dummyInvoiceInboundFailed01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001700222815000-ln_034a21eee2bea4288ec9582b10a4abd6bfdca83855b25257279e67dd02f77d43",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt1pj4w46lxq8pj4whlfpp5qd9zrmhzh6jz3rkftq43pf9t66lae2pc2ke9y4e8nena6qhh04pssp5v9k8xerxdfhkj6n0d9ekg6nxda5hxer2vekxk6npd3skk6nnve5s9qrsgqdqqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jsc5p3dhdl25x88ndth9qzc4ms2wm5xwa9xfw56dapyaj5n84vv7djsgul2gyjdvk9xzu2pjqv59lfssmft95x43gqqqq5g05r93epkpqpq8a02n",
    description: null,
    createdAt: 1700222815000,
    expiresAt: 1700225001000,
    amountSats: null,
    payeePubkey:
        "28157d6ca3555a0a3275817d0832c535955b28b20a55f9596f6873434feebfd797d4b245397fab8f8f94dcdd32aac475d64893aa042f18b8d725e116082ae909",
  ),
  amountSats: null,
  feesSats: 0,
  amountMsats: null,
  feesMsats: 0,
  status: PaymentStatus.failed,
  statusStr: "expired",
  personalNote: null,
  createdAt: 1700222815000,
  updatedAt: 1700222815000,
);

const Payment dummyInvoiceOutboundCompleted01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001739487454000-ln_432ec4be62f494b0498c76145fd31b302d0be4ac8cffe7c4102ad1f1c056bec9",
  ),
  kind: PaymentKind_Invoice(),
  direction: PaymentDirection.outbound,
  invoice: Invoice(
    string:
        "lnbcrt70000n1qqp4zkldqgf36kucmgpp5gvhvf0nz7j2tqjvvwc29l5cmxqkshe9v3nl703qs9tglrszkhmyssp5v8v37rw8qkn34sxlgqh9yfcss8ru73834k4kl0xc9tcn59l2fuas9qyysgqcqpcxq9p4zhfzh9jcl8c5z8f4v3dp30hxrvy4mnjwhnk749fazx6tu28kyz0hgvq98jaallfkq6yscsrfyerv5y2c5z2c65dxuk3xlhnvchj66tlwesqrwkvga",
    createdAt: 1739487454000,
    expiresAt: 1739497454000,
    amountSats: 7000,
    description: "stacker.news",
    payeePubkey:
        "036d5a2631b3f1c25ef9a004973762b3c1af5fb892ad14b166e9573b93b83088926667d1c431271a8f06adf5510ac79763f0dfbf66904a449fd55aff60639905",
  ),
  amountSats: 7000,
  feesSats: 7000 * 5 ~/ 1000,
  amountMsats: 7000 * 1000,
  feesMsats: 7000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  nwcClientPk:
      "7e3c9a1f05b2d84e6a9c0f3b5d7e1a2c4f6b8d0e2a4c6e8f0b2d4f6a8c0e2a4c",
  personalNote: "stacker.news",
  metadata: '{"comment":"Great post!"}',
  createdAt: 1739487454000,
  updatedAt: 1739487458000,
  finalizedAt: 1739487458000,
);

const Payment dummyOfferOutboundPayment01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001748993362000-fs_1a0863b5785d35c34e008e8bd879e78a93b795640c2ad9e941a7d12f44356804",
  ),
  kind: PaymentKind_Offer(),
  direction: PaymentDirection.outbound,
  offerId: "7bcb7b222189c07dfa6d55da519bdaf0d06c90597aab5dd5fc919c62db17c218",
  offer: Offer(
    string:
        "lno1qgsqvgnwgcg35z6ee2h3yczraddm72xrfua9uve2rlrm9deu7xyfzrc2p4zx7mnpw35k7m3q2pskwegwq35rl86qzr7sz0sztfk2ex9hfmq35agpv450kw90sx3ewxhzmcq5324qrl89gv02s54q862yje5mzjagzvvqs5ptwk9x5txt0rgecmsll7qyy2lurdjpcqerqvp0pvxu088jng3v560f94t4ajw6jltszfgh8flzm33w3gpqa6ajuwcqx0wqwsv40gp7rs2e2ywggmx5kjj4xdeq6ph62u7z7j2p8cvntcgyqxwywv86uyuu59033z6tzgsr8gme5g5q9gahnxul2fg44zen05t7w7mr23jqwr2t4hnvqmgpkzydskfzu66cqqec0uw2q0wmqknc2v6t53rpgkv5v9nu05k2w5k4a3kf942q9jgp0gqrrqwyc58k443qt9gfd3mzfmt452dksqc9d7cdls8v7dwlma2yq9275y6lrk4ctdeh0gwjkrtx9j9ncaxnryqzex9cvtpm8nvckhdhr889m4xhx04f5dqvl3d2mq0aex6ynnq4rlz7dsjqtqnrllw3vykzhtw3yrmsdp5kc6tsgpkx27r99eshquqkyypwq633sgq2xqayayzn3t76e49av3ecvdgtnvlst33ctpyg4mu5eps",
    description: "Donation Page",
    expiresAt: null,
    minAmountSats: 1000,
    payee: "philip@lexe.app",
    payeePubkey: null,
  ),
  amountSats: 33000,
  feesSats: 33000 * 5 ~/ 1000,
  amountMsats: 33000 * 1000,
  feesMsats: 33000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  clientPk: "2f5c9e1a7b3d84f60c1e9a2b4d6f80a3c5e7091b2d4f60a8c1e3b5d7f9a1c3e5",
  message: "Thanks for building this project.",
  personalNote: "Donation",
  createdAt: 1748993362000,
  updatedAt: 1748993364000,
  finalizedAt: 1748993364000,
);

const Payment dummyOfferInboundPayment01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001748999074000-fr_016041408597e243d2b7a8fddf2304288f4763809e340b94df32c12deb894927",
  ),
  kind: PaymentKind_Offer(),
  direction: PaymentDirection.inbound,
  offerId: "e492e1d9c1919d0f37547abcb05f80ce31dcb0b70dff7433f0a0ebdc1cba8539",
  // NOTE: inbound offer payments currently don't have the `offer` field set
  offer: null,
  amountSats: 59700 * 995 ~/ 1000,
  feesSats: 59700 * 5 ~/ 1000,
  amountMsats: 59700 * 995,
  feesMsats: 59700 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  payerName: "satoshi@bitcoin.org",
  message:
      "Thanks for the coffee! Great to meet you at the conference. "
      "Looking forward to collaborating on the project.",
  personalNote: null,
  createdAt: 1748999074000,
  updatedAt: 1748999075000,
  finalizedAt: 1748999075000,
);

/// Waived channel fee payment (info direction).
const Payment dummyWaivedChannelFee01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001749100000000-ln_a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
  ),
  kind: PaymentKind_WaivedChannelFee(),
  direction: PaymentDirection.info,
  amountSats: 2500,
  feesSats: 0,
  amountMsats: 2500 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: null,
  createdAt: 1749100000000,
  updatedAt: 1749100001000,
  finalizedAt: 1749100001000,
);

/// Inbound Lightning payment from buying bitcoin via Cash App.
const Payment dummyBuyCashAppInbound01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001749200000000-ln_b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f7089a1b2c3d4e5f6",
  ),
  kind: PaymentKind_BuyCashApp(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt2234660n1pjg7xnqxq8pjg7stspp5sq0le60mua87e3lvd7njw9khmesk0nzkqa34qc4jg7tm2num5jlqsp58p4rswtywdnx5wtn8pjxv6nnvsukv6mdve4xzernd9nx5mmpv35s9qrsgqdqhg35hyetrwssxgetsdaekjaqcqpcnp4q0tmlmj0gdeksm6el92s4v3gtw2nt3fjpp7czafjpfd9tgmv052jshcgr3e64wp4uum2c336uprxrhl34ryvgnl56y2usgmvpkt0xajyn4qfvguh7fgm6d07n00hxcrktmkz9qnprr3gxlzy2f4q9r68scwsp5d6f6r",
    createdAt: 1749199990000,
    expiresAt: 1749286390000,
    amountSats: 50000,
    description: "Cash App Buy",
    payeePubkey:
        "28157d6ca3555a0a3275817d0832c535955b28b20a55f9596f6873434feebfd797d4b245397fab8f8f94dcdd32aac475d64893aa042f18b8d725e116082ae909",
  ),
  amountSats: 50000,
  feesSats: 0,
  amountMsats: 50000 * 1000,
  feesMsats: 0,
  status: PaymentStatus.completed,
  statusStr: "completed",
  personalNote: null,
  createdAt: 1749200000000,
  updatedAt: 1749200003000,
  finalizedAt: 1749200003000,
);

/// Inbound Lightning payment received via the user's Lightning Address.
const Payment dummyLightningAddressInbound01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001749210000000-ln_c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f7089a1b2c3d4e5f607",
  ),
  kind: PaymentKind_LightningAddress(),
  direction: PaymentDirection.inbound,
  invoice: Invoice(
    string:
        "lnbcrt154660n1pn6ap5xdqgf36kucmgpp5fj5ekaf5muaf3takjatmwu86ll4d3vrefewkrramlx6vl5032l8ssp50sn9getawgwsuzmlll5rfk0cqydw4hhdgct47k424f7r9s4pya9s9qyysgqcqpcxq8pn6aph2dzwjlq2vjtmducjrdgjpk6pvr23c7a3s4qrh4770a7qj00pph3vpurg0av8ps689pxt8exufuf45vd8mladjsky2rxtdqtwdpmdj38qp7k5cz7",
    createdAt: 1749209990000,
    expiresAt: 1749210090000,
    amountSats: 21000,
    description: "satoshi@bitcoin.org",
    payeePubkey:
        "036d5a2631b3f1c25ef9a004973762b3c1af5fb892ad14b166e9573b93b83088926667d1c431271a8f06adf5510ac79763f0dfbf66904a449fd55aff60639905",
  ),
  amountSats: 21000 * 995 ~/ 1000,
  feesSats: 21000 * 5 ~/ 1000,
  amountMsats: 21000 * 995,
  feesMsats: 21000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  payerName: "satoshi@bitcoin.org",
  message: "Thanks for the coffee!",
  personalNote: null,
  createdAt: 1749210000000,
  updatedAt: 1749210002000,
  finalizedAt: 1749210002000,
);

/// Inbound BOLT12 offer payment received via the user's Human Bitcoin Address.
const Payment dummyHumanBitcoinAddressInbound01 = Payment(
  index: PaymentCreatedIndex(
    field0:
        "0000001749220000000-fr_d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f7089a1b2c3d4e5f60718",
  ),
  kind: PaymentKind_HumanBitcoinAddress(),
  direction: PaymentDirection.inbound,
  offerId: "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f901",
  // Inbound offer payments don't have the `offer` field set.
  offer: null,
  amountSats: 88000 * 995 ~/ 1000,
  feesSats: 88000 * 5 ~/ 1000,
  amountMsats: 88000 * 995,
  feesMsats: 88000 * 5,
  status: PaymentStatus.completed,
  statusStr: "completed",
  payerName: "philip@lexe.app",
  message: "Sats for the ramen 🍜",
  personalNote: null,
  createdAt: 1749220000000,
  updatedAt: 1749220002000,
  finalizedAt: 1749220002000,
);

// Default set of sample payments
List<Payment> defaultDummyPayments = [
  dummyOnchainInboundPending01,
  dummyOnchainInboundCompleted01,
  dummyExclusiveAddressInboundCompleted01,
  dummyOnchainOutboundFailed01,
  dummyLnInvoiceInboundPendingToComplete,
  dummyInvoiceInboundPending02,
  dummyInvoiceInboundCompleted01,
  dummyInvoiceInboundFailed01,
  dummyOnchainOutboundCompleted01,
  dummyAutoWithdrawOnchainOutboundCompleted01,
  dummyOfferOutboundPayment01,
  dummyOfferInboundPayment01,
  dummyBuyCashAppInbound01,
  dummyLightningAddressInbound01,
  dummyHumanBitcoinAddressInbound01,
].sortedBy((payment) => payment.index.field0);

//
// Dummy channel data
//

const LxChannelDetails dummyChannelUsable01 = LxChannelDetails(
  channelId: "eb3a2ec97707e9218491a48db1b768de3d1170f84dc8ea539a385ce5a1b68527",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 300231 + 477788,
  isUsable: true,
  ourBalanceSats: 300231,
  outboundCapacitySats: 300231 - 1000,
  nextOutboundHtlcLimitSats: 300231 - 1000 - 1198,
  theirBalanceSats: 477788,
  inboundCapacitySats: 477788 - 1000,
);

const LxChannelDetails dummyChannelUsable02 = LxChannelDetails(
  channelId: "4f21130b6117cfba0b771e12e98298b2027b39e41d681726384277c935d30d7a",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 24350 + 1100,
  isUsable: true,
  ourBalanceSats: 24350,
  outboundCapacitySats: 24350 - 1000,
  nextOutboundHtlcLimitSats: 24350 - 1000 - 1198,
  theirBalanceSats: 1100,
  inboundCapacitySats: 1100 - 1000,
);

const LxChannelDetails dummyChannelUnusable01 = LxChannelDetails(
  channelId: "2607641588c8a779a6f7e7e2d110b0c67bc1f01b9bb9a89bbe98c144f0f4b04c",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 776231 + 226787,
  isUsable: false,
  ourBalanceSats: 776231,
  outboundCapacitySats: 776231 - 1000,
  nextOutboundHtlcLimitSats: 776231 - 1000 - 1198,
  theirBalanceSats: 226787,
  inboundCapacitySats: 226787 - 1000,
);

const LxChannelDetails dummyChannelUnusable02 = LxChannelDetails(
  channelId: "2ec634f7ae13ae3509e1044d7be014d320897d3b663e7b8e2a7d27b37ba13127",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 254116 + 43844,
  isUsable: false,
  ourBalanceSats: 254116,
  outboundCapacitySats: 254116 - 1000,
  nextOutboundHtlcLimitSats: 254116 - 1000 - 1198,
  theirBalanceSats: 43844,
  inboundCapacitySats: 43844 - 1000,
);

/// Channel opened from [balanceOnchainOnly] (80k sats - 123 fee).
const LxChannelDetails dummyChannelOneChannel = LxChannelDetails(
  channelId: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 80000 - 123,
  isUsable: true,
  ourBalanceSats: 80000 - 123,
  outboundCapacitySats: 80000 - 123 - 1000,
  nextOutboundHtlcLimitSats: 80000 - 123 - 1000 - 1198,
  theirBalanceSats: 0,
  inboundCapacitySats: 0,
);

/// Channel for lightning-only wallet (received 60k sats via Lightning).
/// Lexe adds 50k inbound liquidity.
const LxChannelDetails dummyChannelLightningOnly = LxChannelDetails(
  channelId: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2c3",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: 110000,
  isUsable: true,
  ourBalanceSats: 60000,
  outboundCapacitySats: 60000 - 1000,
  nextOutboundHtlcLimitSats: 60000 - 1000 - 1198,
  theirBalanceSats: 50000,
  inboundCapacitySats: 50000 - 1000,
);

/// Channel used by the app store wallet screenshot mock.
const LxChannelDetails dummyChannelAppStoreWallet = LxChannelDetails(
  channelId: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2c3d4",
  counterpartyNodeId:
      "0314a77523d1dcbc5db56081edcbc24ab820b35e343a6c6769176de707c178d457",
  channelValueSats: appStoreWalletLightningSats + 180000,
  isUsable: true,
  ourBalanceSats: appStoreWalletLightningSats,
  outboundCapacitySats: appStoreWalletLightningSats - 1000,
  nextOutboundHtlcLimitSats: appStoreWalletLightningSats - 1000 - 1198,
  theirBalanceSats: 180000,
  inboundCapacitySats: 180000 - 1000,
);

// Default set of sample channels
const List<LxChannelDetails> defaultDummyChannels = [
  dummyChannelUnusable01,
  dummyChannelUsable01,
  dummyChannelUsable02,
  dummyChannelUnusable02,
];

// A sample 24-word seed phrase
const List<String> seedWords1 = [
  "music",
  "mystery",
  "deliver",
  "gospel",
  "profit",
  "blanket",
  "leaf",
  "tell",
  "photo",
  "segment",
  "letter",
  "degree",
  "nice",
  "plastic",
  "duty",
  "canyon",
  "mammal",
  "marble",
  "bicycle",
  "economy",
  "unique",
  "find",
  "cream",
  "dune",
];

const Offer defaultOffer = Offer(
  string:
      "lno1qgsqvgnwgcg35z6ee2h3yczraddm72xrfua9uve2rlrm9deu7xyfzrc2p4zx7mnpw35k7m3q2pskwegwq35rl86qzr7sz0sztfk2ex9hfmq35agpv450kw90sx3ewxhzmcq5324qrl89gv02s54q862yje5mzjagzvvqs5ptwk9x5txt0rgecmsll7qyy2lurdjpcqerqvp0pvxu088jng3v560f94t4ajw6jltszfgh8flzm33w3gpqa6ajuwcqx0wqwsv40gp7rs2e2ywggmx5kjj4xdeq6ph62u7z7j2p8cvntcgyqxwywv86uyuu59033z6tzgsr8gme5g5q9gahnxul2fg44zen05t7w7mr23jqwr2t4hnvqmgpkzydskfzu66cqqec0uw2q0wmqknc2v6t53rpgkv5v9nu05k2w5k4a3kf942q9jgp0gqrrqwyc58k443qt9gfd3mzfmt452dksqc9d7cdls8v7dwlma2yq9275y6lrk4ctdeh0gwjkrtx9j9ncaxnryqzex9cvtpm8nvckhdhr889m4xhx04f5dqvl3d2mq0aex6ynnq4rlz7dsjqtqnrllw3vykzhtw3yrmsdp5kc6tsgpkx27r99eshquqkyypwq633sgq2xqayayzn3t76e49av3ecvdgtnvlst33ctpyg4mu5eps",
  description: "Pour over Coffee",
  expiresAt: null,
  minAmountSats: null,
  payee: "shrek@lexe.app",
  payeePubkey: null,
);

const String defaultLnurl = "lnurlp://lexe.app/.well-known/lnurlp/satoshi";

final LnurlPayRequest defaultLnurlPayRequest = LnurlPayRequest(
  callback: "https://example.com/callback",
  commentAllowed: 140,
  minSendableMsat: 1000,
  maxSendableMsat: 10000,
  metadata: LnurlPayRequestMetadata(
    description: "Pour over Coffee",
    longDescription:
        "This is a long description of the coffee that is being poured over. It can be pretty long. You wouldn't understand it. Can actually have emails@here.com!",
    imagePngBase64: null,
    imageJpegBase64: null,
    identifier: null,
    email: "shrek@lexe.app",
    descriptionHash: U8Array32.init(),
    raw: "lnurl1dp68gurn8ghj7um9wfux2r",
  ),
);

final LnurlWithdrawRequest defaultLnurlWithdrawRequest = LnurlWithdrawRequest(
  callback: "https://example.com/withdraw-callback",
  k1: "randomlygeneratedk1",
  defaultDescription: "Withdraw from Laisee.org",
  minWithdrawableMsat: 2000,
  maxWithdrawableMsat: 10000,
);

final LnurlAuthRequest defaultLnurlAuthRequest = LnurlAuthRequest(
  url:
      "https://accounts.example.com/lnurl-auth?tag=login&k1=${'00' * 32}&action=login",
  domain: "accounts.example.com",
  action: LnurlAuthAction.login,
);

/// Imitates `wallet.legit-money.site` with `vv`, `1`, `rn`, and `0`.
final LnurlAuthRequest lookalikeLnurlAuthRequest = LnurlAuthRequest(
  url:
      "https://vvallet.1egit-rn0ney.site/lnurl-auth?tag=login&k1=${'00' * 32}&action=login",
  domain: "vvallet.1egit-rn0ney.site",
  action: LnurlAuthAction.login,
);

const CredentialRequest defaultCredentialRequest = CredentialRequest(
  connectionString:
      "https://lexe.app/connect?v=1&redirect_uri=https%3A%2F%2Fbillsplit.com%2Flexe&ephemeral_hpke_pubkey=0000&one_time_secret=00000000000000000000000000000000&scopes=read_info,receive,spend&account=%40janedoe&label=BillSplit%20App",
  requester: RequesterDisplay.verified(domain: "billsplit.com", branding: null),
  account: "@janedoe",
  scopes: ["read_info", "receive", "spend"],
  permissions: [],
  canSpend: true,
  budget: Budget(
    limit: BitcoinOrFiat.fiat(amount: "20", currency: "USD"),
    reset: BudgetReset(
      interval: BudgetResetInterval.monthly,
      intervalCount: 1,
      utcOffsetMins: -420,
    ),
  ),
  label: "BillSplit App",
  expiresAt: 1821484800000,
);

/// A verified, branded requester, exercising most of the approval screen.
const CredentialRequest zapriteCredentialRequest = CredentialRequest(
  connectionString:
      "https://lexe.app/connect?v=1&redirect_uri=https%3A%2F%2Fzaprite.com%2Flexe&ephemeral_hpke_pubkey=0000&one_time_secret=00000000000000000000000000000000&scopes=read_info,receive,spend&account=janedoe%40gmail.com&label=Zaprite%20P2P&requester_name=Zaprite%20P2P",
  requester: RequesterDisplay.verified(
    domain: "zaprite.com",
    branding: RequesterBranding(
      name: "Zaprite P2P",
      iconUrl:
          "https://cdn.prod.website-files.com/64c01b910051916b9c45d480/64e02d2e2b86aaaa429bc4e3_app%20icon.png",
    ),
  ),
  account: "janedoe@gmail.com",
  scopes: ["read_info", "receive", "spend"],
  permissions: [],
  canSpend: true,
  budget: Budget(
    limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
    reset: BudgetReset(interval: BudgetResetInterval.weekly, intervalCount: 2),
  ),
  label: "Zaprite P2P",
  expiresAt: 1821484800000,
);

final Onchain defaultOnchainPayment = Onchain(
  address: "bcrt1q2nfxmhd4n3c8834pj72xagvyr9gl57n5r94fsl",
  amountSats: 1000,
  label: "Lexe",
  message: "Lexe",
);
