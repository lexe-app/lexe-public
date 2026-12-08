import 'dart:async' show Completer, TimeoutException;

import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show Balance, FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/types.dart'
    show
        AuthMethod_LnurlAuth,
        BestPaymentUriMethods,
        ClaimMethod_LnurlWithdraw,
        ClientPaymentId,
        Network,
        Onchain,
        PaymentMethod;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/design_mode/mocks.dart' as mocks;
import 'package:lexeapp/result.dart';
import 'package:lexeapp/route/lnurl_auth.dart' show LnurlAuthPage;
import 'package:lexeapp/route/send/page.dart' show SendPaymentAmountPage;
import 'package:lexeapp/route/uri/page.dart'
    show OpenUriPage, SendOrClaimChoiceSheet, pushUriFlow;
import 'package:lexeapp/route/uri/state.dart' show NeedUriState;

import 'mocks/mock_app_handle.dart' show MockAppHandleConfigurable;

const address = 'bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4';

void main() {
  late MockAppHandleConfigurable app;
  late ValueNotifier<FiatRate?> fiatRate;
  late ValueNotifier<FiatRates?> fiatRates;

  setUpAll(() async {
    Intl.defaultLocale = 'en_US';
    await app_rs_dart.init();
  });

  setUp(() {
    app = MockAppHandleConfigurable();
    fiatRate = ValueNotifier(null);
    fiatRates = ValueNotifier(null);
  });

  tearDown(() {
    fiatRate.dispose();
    fiatRates.dispose();
  });

  NeedUriState uriFlowCtx() => NeedUriState(
    app: app,
    configNetwork: Network.mainnet,
    balance: const Balance(
      totalSats: 100000,
      onchainSats: 50000,
      lightningSats: 50000,
      lightningUsableSats: 50000,
      lightningMaxSendableSats: 50000,
    ),
    clientPaymentId: ClientPaymentId.generate(),
    fiatRate: fiatRate,
    fiatRates: fiatRates,
  );

  const onchain = BestPaymentUriMethods(
    paymentMethod: PaymentMethod.onchain(Onchain(address: address)),
  );

  testWidgets('shows a spinner, then the send flow for the URI', (
    tester,
  ) async {
    // The node's balance isn't known yet.
    final pendingCtx = Completer<Result<NeedUriState, TimeoutException>>();

    await tester.pumpWidget(
      MaterialApp(
        home: OpenUriPage(
          app: app,
          best: Future.value(const Ok(onchain)),
          fiatRate: fiatRate,
          fiatRates: fiatRates,
          uriFlowCtx: pendingCtx.future,
        ),
      ),
    );
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    // The spinner centers on the screen, not on the body below the app bar.
    expect(
      tester.getCenter(find.byType(CircularProgressIndicator)),
      tester.getCenter(find.byType(OpenUriPage)),
    );

    pendingCtx.complete(Ok(uriFlowCtx()));
    await tester.pumpAndSettle();
    expect(find.byType(SendPaymentAmountPage), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);
  });

  testWidgets('shows why the URI failed to load', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: OpenUriPage(
          app: app,
          best: Future.value(const Err('Invalid address format')),
          fiatRate: fiatRate,
          fiatRates: fiatRates,
          // The error doesn't wait for the node.
          uriFlowCtx:
              Completer<Result<NeedUriState, TimeoutException>>().future,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text("Couldn't open link"), findsOneWidget);
    expect(find.textContaining('Invalid address format'), findsOneWidget);
  });

  testWidgets('shows the approval page for an auth URI', (tester) async {
    final lnurlAuth = BestPaymentUriMethods(
      authMethod: AuthMethod_LnurlAuth(mocks.defaultLnurlAuthRequest),
    );

    await tester.pumpWidget(
      MaterialApp(
        home: OpenUriPage(
          app: app,
          best: Future.value(Ok(lnurlAuth)),
          fiatRate: fiatRate,
          fiatRates: fiatRates,
          // The approval doesn't wait for the node.
          uriFlowCtx:
              Completer<Result<NeedUriState, TimeoutException>>().future,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.byType(LnurlAuthPage), findsOneWidget);
  });

  testWidgets('closes when the user picks neither send nor claim', (
    tester,
  ) async {
    final sendOrClaim = BestPaymentUriMethods(
      paymentMethod: onchain.paymentMethod,
      claimMethod: ClaimMethod_LnurlWithdraw(
        httpUrl: "https://lexe.app/withdraw",
        withdrawRequest: mocks.defaultLnurlWithdrawRequest,
      ),
    );

    await tester.pumpWidget(const MaterialApp(home: Scaffold()));
    final flowResult = pushUriFlow(
      context: tester.element(find.byType(Scaffold)),
      app: app,
      best: Future.value(Ok(sendOrClaim)),
      fiatRate: fiatRate,
      fiatRates: fiatRates,
      uriFlowCtx: Future.value(Ok(uriFlowCtx())),
    );
    // The spinner never settles, so pump the sheet in.
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(SendOrClaimChoiceSheet), findsOneWidget);

    // Dismiss the sheet by tapping outside it.
    await tester.tapAt(const Offset(10, 10));
    await tester.pumpAndSettle();
    expect(find.byType(OpenUriPage), findsNothing);
    expect(await flowResult, null);
  });
}
