import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/types.dart'
    show
        BitcoinOrFiat,
        Budget,
        BudgetReset,
        BudgetResetInterval,
        CredentialDecision,
        CredentialDecision_Approve,
        CredentialRequest,
        RequesterDisplay;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/route/lexe_connect.dart' show LexeConnectPage;

import 'mocks/mock_app_handle.dart'
    show MockAppHandleConfigurable, respondCredentialRequest;

const usd = FiatRate(fiat: "USD", rate: 50000);
const usdOnly = FiatRates(timestampMs: 0, rates: [usd]);

void main() {
  setUpAll(() async {
    Intl.defaultLocale = 'en_US';
    await app_rs_dart.init();
  });

  testWidgets('removing the requested limit approves without a budget', (
    tester,
  ) async {
    final app = MockAppHandleConfigurable();
    CredentialDecision? decision;
    app.mock(respondCredentialRequest, (args) async {
      decision = args.$2;
      return null;
    });
    final fiatRate = ValueNotifier<FiatRate?>(usd);
    addTearDown(fiatRate.dispose);
    final fiatRates = ValueNotifier<FiatRates?>(usdOnly);
    addTearDown(fiatRates.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: LexeConnectPage(
          app: app,
          fiatRate: fiatRate,
          fiatRates: fiatRates,
          request: const CredentialRequest(
            connectionString: "https://lexe.app/connect",
            requester: RequesterDisplay.verified(
              domain: "billsplit.com",
              branding: null,
            ),
            scopes: ["spend"],
            permissions: [],
            canSpend: true,
            budget: Budget(
              limit: BitcoinOrFiat.fiat(amount: "20.00", currency: "USD"),
              reset: BudgetReset(
                interval: BudgetResetInterval.monthly,
                intervalCount: 1,
                utcOffsetMins: -420,
              ),
            ),
          ),
        ),
      ),
    );
    expect(find.text("\$20.00 USD"), findsOneWidget);
    expect(find.text("every month · UTC\u22127"), findsOneWidget);
    // The credential is budgeted, so there is no warning card.
    expect(find.textContaining("can spend your entire balance"), findsNothing);

    await tester.tap(find.text("\$20.00 USD"));
    await tester.pumpAndSettle();
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    await tester.tap(find.text("Save"));
    await tester.pumpAndSettle();
    expect(find.text("No limit"), findsOneWidget);
    // The credential is now unbudgeted, so the warning card shows.
    expect(
      find.textContaining("can spend your entire balance"),
      findsOneWidget,
    );

    // Approve is far enough down the page that it is only built once scrolled
    // to.
    await tester.scrollUntilVisible(
      find.text("Approve"),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text("Approve"));
    await tester.pump();
    final approve = decision! as CredentialDecision_Approve;
    expect(approve.budget, isNull);
    // The request asked for a budget, so the expiration was prefilled once, as
    // never. Removing the budget doesn't change it.
    expect(approve.expiresAt, isNull);

    // The checkmark shows, then closes itself.
    await tester.pump();
    expect(find.text("Connected"), findsOneWidget);
    await tester.pump(const Duration(seconds: 2));
    await tester.pump(const Duration(seconds: 1));
    expect(find.text("Connected"), findsNothing);
  });
}
