import 'dart:async' show unawaited;

import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/types.dart'
    show BitcoinOrFiat, Budget, BudgetReset, BudgetResetInterval;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/components.dart' show LxBackButton;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput;
import 'package:lexeapp/route/clients.dart'
    show
        BudgetEditor,
        BudgetEditorController,
        BudgetEditorState,
        EditBudgetPage,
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

  testWidgets('a fixed reset shows the summary in place of the picker', (
    tester,
  ) async {
    final controller = BudgetEditorController.fromBudget(
      const Budget(
        limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000),
        reset: BudgetReset(
          interval: BudgetResetInterval.monthly,
          intervalCount: 1,
        ),
      ),
    );
    addTearDown(controller.dispose);
    await pumpBudgetEditor(tester, controller, resetFixed: true);

    expect(find.textContaining("every\u00a0month"), findsOneWidget);
    expect(find.text("Monthly"), findsNothing);
    expect(find.text("Never"), findsNothing);
  });

  test('a UTC offset is formatted in hours, and minutes if any', () {
    expect(formatUtcOffset(0), "UTC");
    expect(formatUtcOffset(-420), "UTC\u22127");
    expect(formatUtcOffset(330), "UTC+5:30");
    expect(formatUtcOffset(-705), "UTC\u221211:45");
  });

  test("a controller rounds a budget's limit as the field shows it", () {
    final fiat = BudgetEditorController.fromBudget(
      const Budget(
        limit: BitcoinOrFiat.fiat(amount: "20.129", currency: "USD"),
      ),
    );
    addTearDown(fiat.dispose);
    expect(
      fiat.limit.value,
      const BitcoinOrFiat.fiat(amount: "20.13", currency: "USD"),
    );

    final bitcoin = BudgetEditorController.fromBudget(
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 123456789)),
    );
    addTearDown(bitcoin.dispose);
    expect(
      bitcoin.limit.value,
      const BitcoinOrFiat.bitcoin(amountMsats: 123456000),
    );
  });

  testWidgets('saving an edited budget writes it back and pops', (
    tester,
  ) async {
    final controller = BudgetEditorController.fromBudget(
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000)),
    );
    addTearDown(controller.dispose);
    await pushEditBudgetPage(tester, controller);

    await typeAmount(tester, '30000');
    await tester.tap(find.text("Weekly"));
    await tester.pumpAndSettle();
    await tester.tap(find.text("Save"));
    await tester.pumpAndSettle();
    expect(find.byType(EditBudgetPage), findsNothing);
    expect(
      controller.budget(),
      const Budget(
        limit: BitcoinOrFiat.bitcoin(amountMsats: 30000000),
        reset: BudgetReset(
          interval: BudgetResetInterval.weekly,
          intervalCount: 1,
        ),
      ),
    );
  });

  testWidgets('backing out of an edited budget leaves it as it was', (
    tester,
  ) async {
    final controller = BudgetEditorController.fromBudget(
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000)),
    );
    addTearDown(controller.dispose);
    await pushEditBudgetPage(tester, controller);

    await typeAmount(tester, '30000');
    await tester.tap(find.byType(LxBackButton));
    await tester.pumpAndSettle();
    expect(find.byType(EditBudgetPage), findsNothing);
    expect(
      controller.budget(),
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000)),
    );
  });

  testWidgets("an emptied limit can't be saved", (tester) async {
    final controller = BudgetEditorController.fromBudget(
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000)),
    );
    addTearDown(controller.dispose);
    await pushEditBudgetPage(tester, controller);

    await typeAmount(tester, '');
    await tester.tap(find.text("Save"));
    await tester.pumpAndSettle();
    expect(find.byType(EditBudgetPage), findsOneWidget);
    expect(
      controller.budget(),
      const Budget(limit: BitcoinOrFiat.bitcoin(amountMsats: 20000000)),
    );
  });

  testWidgets('a limit saved off comes back as requested', (tester) async {
    final controller = BudgetEditorController.fromBudget(
      const Budget(
        limit: BitcoinOrFiat.fiat(amount: "20.00", currency: "USD"),
        reset: BudgetReset(
          interval: BudgetResetInterval.monthly,
          intervalCount: 1,
        ),
      ),
    );
    addTearDown(controller.dispose);
    await pushEditBudgetPage(
      tester,
      controller,
      fixedCurrency: "USD",
      resetFixed: true,
    );
    // Emptying the field first doesn't lose the limit either.
    await typeAmount(tester, '');
    await toggleLimited(tester);
    await tester.tap(find.text("Save"));
    await tester.pumpAndSettle();
    expect(controller.budget(), isNull);

    await pushEditBudgetPage(
      tester,
      controller,
      fixedCurrency: "USD",
      resetFixed: true,
    );
    await toggleLimited(tester);
    expect(find.text("\$"), findsOneWidget);
    expect(amountText(tester), "20");
    expect(find.textContaining("\$20.00\u00a0USD"), findsOneWidget);
    await tester.tap(find.text("Save"));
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
}

/// Mount a [BudgetEditor] offering USD, returning the key its state is read
/// through.
Future<GlobalKey<BudgetEditorState>> pumpBudgetEditor(
  WidgetTester tester,
  BudgetEditorController controller, {
  bool resetFixed = false,
}) async {
  final key = GlobalKey<BudgetEditorState>();
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        body: BudgetEditor(
          key: key,
          controller: controller,
          fiatRate: usd,
          fiatRates: usdOnly,
          resetFixed: resetFixed,
        ),
      ),
    ),
  );
  return key;
}

/// Push an [EditBudgetPage] for [controller], offering USD.
Future<void> pushEditBudgetPage(
  WidgetTester tester,
  BudgetEditorController controller, {
  String? fixedCurrency,
  bool resetFixed = false,
}) async {
  await tester.pumpWidget(const MaterialApp(home: Scaffold()));
  unawaited(
    EditBudgetPage.show(
      context: tester.element(find.byType(Scaffold)),
      controller: controller,
      fiatRate: usd,
      fiatRates: usdOnly,
      fixedCurrency: fixedCurrency,
      resetFixed: resetFixed,
    ),
  );
  await tester.pumpAndSettle();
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

/// Flip the switch for whether to limit spending at all.
Future<void> toggleLimited(WidgetTester tester) async {
  await tester.tap(find.byType(Switch));
  await tester.pumpAndSettle();
}
