import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/types.dart'
    show BitcoinOrFiat, Budget, BudgetReset, BudgetResetInterval;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput;
import 'package:lexeapp/route/clients.dart'
    show
        BudgetEditor,
        BudgetEditorController,
        BudgetEditorState,
        formatUtcOffset;
import 'package:lexeapp/style.dart' show LxIcons;

const usd = FiatRate(fiat: "USD", rate: 50000);
const usdOnly = FiatRates(timestampMs: 0, rates: [usd]);

void main() {
  setUpAll(() async {
    Intl.defaultLocale = 'en_US';
    await app_rs_dart.init();
  });

  testWidgets('a limit typed in fiat is a fiat budget', (tester) async {
    final controller = BudgetEditorController();
    addTearDown(controller.dispose);
    await pumpBudgetEditor(tester, controller);

    await toggleInputCurrency(tester);
    await typeAmount(tester, '20');
    expect(
      controller.budget(),
      const Budget(
        limit: BitcoinOrFiat.fiat(amount: "20.00", currency: "USD"),
      ),
    );

    await tester.tap(find.text("Monthly"));
    await tester.pumpAndSettle();
    expect(
      controller.budget(),
      const Budget(
        limit: BitcoinOrFiat.fiat(amount: "20.00", currency: "USD"),
        reset: BudgetReset(
          interval: BudgetResetInterval.monthly,
          intervalCount: 1,
        ),
      ),
    );
  });

  testWidgets('an untouched limit is a budget of zero', (tester) async {
    final controller = BudgetEditorController();
    addTearDown(controller.dispose);
    final key = await pumpBudgetEditor(tester, controller);

    // The field opens showing 0, which is a valid limit.
    expect(amountText(tester), "0");
    expect(key.currentState!.validate(), isTrue);
    expect(
      controller.budget(),
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 0)),
    );

    // An emptied field is not.
    await typeAmount(tester, '');
    expect(key.currentState!.validate(), isFalse);
  });

  test('a UTC offset is formatted in hours, and minutes if any', () {
    expect(formatUtcOffset(0), "UTC");
    expect(formatUtcOffset(-420), "UTC\u22127");
    expect(formatUtcOffset(330), "UTC+5:30");
    expect(formatUtcOffset(-705), "UTC\u221211:45");
  });
}

/// Mount a [BudgetEditor] offering USD, returning the key its state is read
/// through.
Future<GlobalKey<BudgetEditorState>> pumpBudgetEditor(
  WidgetTester tester,
  BudgetEditorController controller,
) async {
  final key = GlobalKey<BudgetEditorState>();
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        body: BudgetEditor(
          key: key,
          controller: controller,
          fiatRate: usd,
          fiatRates: usdOnly,
        ),
      ),
    ),
  );
  return key;
}

/// The amount field, apart from the interval count field.
final Finder amountField = find.descendant(
  of: find.byType(PaymentAmountInput),
  matching: find.byType(TextField),
);

/// The text the amount field is currently displaying.
String amountText(WidgetTester tester) =>
    tester.widget<TextField>(amountField).controller!.text;

/// Replace the amount field's contents, as a paste would.
Future<void> typeAmount(WidgetTester tester, String text) async {
  await tester.enterText(amountField, text);
  await tester.pump();
}

/// Tap the amount's other-currency line, switching the field's currency.
Future<void> toggleInputCurrency(WidgetTester tester) async {
  await tester.tap(find.byIcon(LxIcons.swapCurrency));
  await tester.pumpAndSettle();
}
