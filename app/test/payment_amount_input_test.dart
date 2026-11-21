import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart' show Intl;
import 'package:lexeapp/components/payment_amount_input.dart'
    show PaymentAmountInput, PaymentAmountInputState;
import 'package:lexeapp/result.dart' show Ok, Result;
import 'package:lexeapp/style.dart' show LxIcons;

const usd = FiatRate(fiat: "USD", rate: 50000);
const eur = FiatRate(fiat: "EUR", rate: 40000);
const usdEur = FiatRates(timestampMs: 0, rates: [usd, eur]);

void main() {
  setUpAll(() async {
    Intl.defaultLocale = 'en_US';
    await app_rs_dart.init();
  });

  group('exposes typed amounts as msat', () {
    testWidgets('whole-sat mode scales sats up to msat', (tester) async {
      final key = await pumpAmountInput(tester);

      await type(tester, '2');
      expect(key.currentState!.msat.value, 2000);

      await type(tester, '1234');
      expect(key.currentState!.msat.value, 1234000);
    });

    testWidgets('decimal mode reads sub-sat precision', (tester) async {
      final key = await pumpAmountInput(tester, decimal: true);

      await type(tester, '1.5');
      expect(key.currentState!.msat.value, 1500);

      await type(tester, '0.001');
      expect(key.currentState!.msat.value, 1);

      await type(tester, '12.345');
      expect(key.currentState!.msat.value, 12345);
    });

    testWidgets('whole-sat mode rejects the decimal separator', (tester) async {
      final key = await pumpAmountInput(tester);
      await type(tester, '5');
      await type(tester, '5.5');

      expect(fieldText(tester), '5');
      expect(key.currentState!.msat.value, 5000);
    });
  });

  group('seeds from initialMsatValue', () {
    // `(initialMsatValue, displayed text, exposed msat)`.
    const wholeSatSeeds = <(int?, String, int)>[
      (null, '0', 0),
      (0, '0', 0),
      (1000, '1', 1000),
      (1500, '1', 1000),
      (123456789, '123,456', 123456000),
    ];
    for (final (initial, text, msat) in wholeSatSeeds) {
      testWidgets('whole-sat mode: $initial msat', (tester) async {
        final key = await pumpAmountInput(tester, initialMsatValue: initial);
        expect(fieldText(tester), text);
        expect(key.currentState!.msat.value, msat);
      });
    }

    // `(initialMsatValue, displayed text, exposed msat)`.
    const decimalSeeds = <(int?, String, int)>[
      (null, '0', 0),
      (1, '0.001', 1),
      (1500, '1.5', 1500),
      (12345, '12.345', 12345),
      (1000500, '1,000.5', 1000500),
    ];
    for (final (initial, text, msat) in decimalSeeds) {
      testWidgets('decimal mode: $initial msat', (tester) async {
        final key = await pumpAmountInput(
          tester,
          decimal: true,
          initialMsatValue: initial,
        );
        expect(fieldText(tester), text);
        expect(key.currentState!.msat.value, msat);
      });
    }

    testWidgets('re-entering the displayed text leaves msat unchanged', (
      tester,
    ) async {
      for (final decimal in [false, true]) {
        for (final initial in [0, 1, 1500, 12345, 1000500, 123456789]) {
          final key = await pumpAmountInput(
            tester,
            decimal: decimal,
            initialMsatValue: initial,
          );
          final seeded = key.currentState!.msat.value;

          await type(tester, fieldText(tester));

          expect(
            key.currentState!.msat.value,
            seeded,
            reason: 'decimal: $decimal, initialMsatValue: $initial',
          );
        }
      }
    });
  });

  group('an empty field has no amount', () {
    testWidgets('whole-sat mode', (tester) async {
      final key = await pumpAmountInput(tester);
      await type(tester, '5');
      await type(tester, '');

      expect(key.currentState!.msat.value, isNull);
    });

    testWidgets('decimal mode', (tester) async {
      final key = await pumpAmountInput(tester, decimal: true);
      await type(tester, '5');
      await type(tester, '');

      expect(key.currentState!.msat.value, isNull);
    });
  });

  testWidgets('onMsatAmountChanged reports what msat reports', (tester) async {
    int? reportedMsat;
    final key = await pumpAmountInput(
      tester,
      onMsatAmountChanged: (msat) => reportedMsat = msat,
    );

    for (final text in ['1', '12', '120', '']) {
      await type(tester, text);
      expect(
        reportedMsat,
        key.currentState!.msat.value,
        reason: 'typed "$text"',
      );
    }
  });

  testWidgets('validate is handed msat, not the field value', (tester) async {
    int? validateMsatAmount;
    final key = await pumpAmountInput(
      tester,
      validate: ({required int msat}) {
        validateMsatAmount = msat;
        return const Ok(());
      },
    );

    // The field shows sats; validate must be handed the msat equivalent.
    for (final (text, msat) in [('2', 2000), ('1234', 1234000), ('0', 0)]) {
      // Reset value from previous loop.
      validateMsatAmount = null;
      await type(tester, text);

      expect(key.currentState!.validate(), isTrue, reason: 'typed "$text"');
      expect(validateMsatAmount, msat, reason: 'typed "$text"');
    }
  });

  group('rejects zero when allowZero is false', () {
    testWidgets('whole-sat mode', (tester) async {
      final key = await pumpAmountInput(tester, allowZero: false);
      await type(tester, '0');

      expect(key.currentState!.validate(), isFalse);
    });

    testWidgets('decimal mode', (tester) async {
      final key = await pumpAmountInput(
        tester,
        allowZero: false,
        decimal: true,
      );
      await type(tester, '0');

      expect(key.currentState!.validate(), isFalse);
    });
  });

  group('rejects an empty field when allowEmpty is false', () {
    testWidgets('whole-sat mode', (tester) async {
      final key = await pumpAmountInput(tester, allowEmpty: false);
      await type(tester, '');

      expect(key.currentState!.validate(), isFalse);
    });

    testWidgets('decimal mode', (tester) async {
      final key = await pumpAmountInput(
        tester,
        allowEmpty: false,
        decimal: true,
      );
      await type(tester, '');

      expect(key.currentState!.validate(), isFalse);
    });
  });

  group('shows the amount in fiat', () {
    testWidgets('no fiat line if no given rate', (tester) async {
      await pumpAmountInput(tester, fiatRate: null);
      await type(tester, '2000');

      expect(find.textContaining("\$"), findsNothing);
      expect(find.byIcon(LxIcons.swapCurrency), findsNothing);
    });

    testWidgets('converts the typed amount', (tester) async {
      await pumpAmountInput(tester, fiatRate: usd);
      await type(tester, '2000');

      expect(find.text("\$1.00"), findsOneWidget);
    });

    testWidgets('an empty field shows zero', (tester) async {
      await pumpAmountInput(tester, fiatRate: usd);
      await type(tester, '');

      expect(find.text("\$0.00"), findsOneWidget);
    });
  });

  group('switches the field to fiat', () {
    testWidgets('the field takes fiat and msat follows', (tester) async {
      final key = await pumpAmountInput(tester, fiatRate: usd);
      await type(tester, '2000');

      // Trailing decimal zeros are trimmed, like the BTC field does for msat.
      await toggleInputCurrency(tester);
      expect(fieldText(tester), "1");
      expect(key.currentState!.msat.value, 2000000);
      expect(find.text("₿2,000"), findsOneWidget);

      await type(tester, '2.50');
      expect(key.currentState!.msat.value, 5000000);
      expect(find.text("₿5,000"), findsOneWidget);

      await toggleInputCurrency(tester);
      expect(fieldText(tester), "5,000");
      expect(find.text("\$2.50"), findsOneWidget);
    });

    testWidgets('switching never changes the amount', (tester) async {
      // ₿2,000 is $1.3417, shown as "1.34", which reads back as ₿1,997.
      final key = await pumpAmountInput(
        tester,
        fiatRate: const FiatRate(fiat: "USD", rate: 67086.57),
        initialMsatValue: 2000000,
      );

      await toggleInputCurrency(tester);
      expect(fieldText(tester), "1.34");
      expect(key.currentState!.msat.value, 2000000);

      await toggleInputCurrency(tester);
      expect(fieldText(tester), "2,000");
      expect(key.currentState!.msat.value, 2000000);
    });

    testWidgets('validate checks the amount, not the fiat text', (
      tester,
    ) async {
      // ₿2,000 shows as "1.34" in fiat, which would read back as ₿1,997.
      int? validateMsatAmount;
      final key = await pumpAmountInput(
        tester,
        fiatRate: const FiatRate(fiat: "USD", rate: 67086.57),
        initialMsatValue: 2000000,
        validate: ({required int msat}) {
          validateMsatAmount = msat;
          return const Ok(());
        },
      );
      await toggleInputCurrency(tester);

      expect(key.currentState!.validate(), isTrue);
      expect(validateMsatAmount, 2000000);
    });

    testWidgets('typed fiat rounds to whole sats', (tester) async {
      final key = await pumpAmountInput(
        tester,
        fiatRate: const FiatRate(fiat: "USD", rate: 30000),
      );
      await toggleInputCurrency(tester);

      // $0.01 is 33.33 sats.
      await type(tester, '0.01');
      expect(key.currentState!.msat.value, 33000);
    });

    testWidgets('typed fiat rounds to msat in decimal mode', (tester) async {
      final key = await pumpAmountInput(
        tester,
        decimal: true,
        fiatRate: const FiatRate(fiat: "USD", rate: 30000),
      );
      await toggleInputCurrency(tester);

      await type(tester, '0.01');
      expect(key.currentState!.msat.value, 33333);
    });

    testWidgets("the field follows the currency's decimal places", (
      tester,
    ) async {
      final key = await pumpAmountInput(
        tester,
        fiatRate: const FiatRate(fiat: "JPY", rate: 7000000),
      );
      await toggleInputCurrency(tester);

      // JPY has no decimals, so the separator is rejected. ¥1 is 14.29 sats.
      await type(tester, '1');
      await type(tester, '1.5');
      expect(fieldText(tester), "1");
      expect(key.currentState!.msat.value, 14000);
    });

    testWidgets('validate and onMsatAmountChanged get the converted msat', (
      tester,
    ) async {
      int? validateMsatAmount;
      int? reportedMsat;
      final key = await pumpAmountInput(
        tester,
        fiatRate: usd,
        onMsatAmountChanged: (msat) => reportedMsat = msat,
        validate: ({required int msat}) {
          validateMsatAmount = msat;
          return const Ok(());
        },
      );
      await toggleInputCurrency(tester);

      await type(tester, '2.50');
      expect(reportedMsat, 5000000);
      expect(key.currentState!.validate(), isTrue);
      expect(validateMsatAmount, 5000000);
    });

    testWidgets('fiat that rounds to zero sats is rejected', (tester) async {
      // $0.01 is 0.02 sats.
      final key = await pumpAmountInput(
        tester,
        allowZero: false,
        fiatRate: const FiatRate(fiat: "USD", rate: 50000000),
      );
      await toggleInputCurrency(tester);

      await type(tester, '0.01');
      expect(key.currentState!.msat.value, 0);
      expect(key.currentState!.validate(), isFalse);
    });
  });

  group('picks the input currency from the symbol', () {
    testWidgets('the symbol opens nothing without all rates', (tester) async {
      await pumpAmountInput(tester, fiatRate: usd);

      await openInputCurrencyMenu(tester, "₿");
      expect(find.byType(RadioListTile<String>), findsNothing);
    });

    testWidgets('the symbol opens the menu with all rates', (tester) async {
      await pumpAmountInput(tester, fiatRate: usd, fiatRates: usdEur);

      await openInputCurrencyMenu(tester, "₿");
      expect(find.byType(RadioListTile<String>), findsWidgets);
    });

    testWidgets('the menu lists sats, then the currencies with a rate', (
      tester,
    ) async {
      await pumpAmountInput(tester, fiatRate: usd, fiatRates: usdEur);
      await openInputCurrencyMenu(tester, "₿");

      expect(inputCurrencyCodes(tester), ["BTC", "USD", "EUR"]);
      expect(find.text("Bitcoin (sats)"), findsOneWidget);
      expect(find.text("Japanese Yen"), findsNothing);
    });

    testWidgets('the menu marks the current input currency', (tester) async {
      await pumpAmountInput(tester, fiatRate: usd, fiatRates: usdEur);
      await type(tester, '2000');
      await openInputCurrencyMenu(tester, "₿");
      expect(selectedInputCurrency(tester), "BTC");
      await pickInputCurrency(tester, "BTC");
      expect(fieldText(tester), "2,000");

      await toggleInputCurrency(tester);
      expect(fieldText(tester), "1");
      await openInputCurrencyMenu(tester, "\$");
      expect(selectedInputCurrency(tester), "USD");
    });

    testWidgets('picking a currency switches the field to it', (tester) async {
      // ₿2,000 is $1.00, or €0.80.
      final key = await pumpAmountInput(
        tester,
        fiatRate: usd,
        fiatRates: usdEur,
      );
      await type(tester, '2000');

      // BTC → EUR, via the menu.
      await openInputCurrencyMenu(tester, "₿");
      await pickInputCurrency(tester, "EUR");
      expect(find.text("€"), findsOneWidget);
      expect(fieldText(tester), "0.8");
      expect(find.text("₿2,000"), findsOneWidget);

      // EUR → USD, via the menu.
      await openInputCurrencyMenu(tester, "€");
      await pickInputCurrency(tester, "USD");
      expect(find.text("\$"), findsOneWidget);
      expect(fieldText(tester), "1");
      expect(find.text("₿2,000"), findsOneWidget);

      // USD → BTC, via the swap line.
      await toggleInputCurrency(tester);
      expect(find.text("₿"), findsOneWidget);
      expect(fieldText(tester), "2,000");
      expect(find.text("\$1.00"), findsOneWidget);

      // BTC → USD: the swap returns to the last picked currency.
      await toggleInputCurrency(tester);
      expect(find.text("\$"), findsOneWidget);
      expect(fieldText(tester), "1");
      expect(find.text("₿2,000"), findsOneWidget);

      // None of it touched the amount.
      expect(key.currentState!.msat.value, 2000000);
    });

    testWidgets('picking sats switches the field back', (tester) async {
      final key = await pumpAmountInput(
        tester,
        fiatRate: usd,
        fiatRates: usdEur,
      );
      await type(tester, '2000');
      await toggleInputCurrency(tester);
      expect(fieldText(tester), "1");

      await openInputCurrencyMenu(tester, "\$");
      await pickInputCurrency(tester, "BTC");
      expect(fieldText(tester), "2,000");
      expect(key.currentState!.msat.value, 2000000);
      expect(find.text("\$1.00"), findsOneWidget);
    });

    testWidgets('picking while already typing fiat keeps the amount', (
      tester,
    ) async {
      final key = await pumpAmountInput(
        tester,
        fiatRate: usd,
        fiatRates: usdEur,
      );
      await type(tester, '2000');
      await toggleInputCurrency(tester);
      expect(fieldText(tester), "1");

      await openInputCurrencyMenu(tester, "\$");
      await pickInputCurrency(tester, "EUR");
      expect(fieldText(tester), "0.8");
      expect(key.currentState!.msat.value, 2000000);
    });
  });
}

/// Mount a [PaymentAmountInput], returning the key its state is read through.
Future<GlobalKey<PaymentAmountInputState>> pumpAmountInput(
  WidgetTester tester, {
  bool decimal = false,
  bool allowEmpty = true,
  bool allowZero = true,
  FiatRate? fiatRate,
  FiatRates? fiatRates,
  int? initialMsatValue,
  ValueChanged<int?>? onMsatAmountChanged,
  Result<(), String> Function({required int msat})? validate,
}) async {
  final key = GlobalKey<PaymentAmountInputState>();
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        body: PaymentAmountInput(
          key: key,
          allowEmpty: allowEmpty,
          allowZero: allowZero,
          decimal: decimal,
          fiatRate: fiatRate,
          fiatRates: fiatRates,
          initialMsatValue: initialMsatValue,
          onMsatAmountChanged: onMsatAmountChanged,
          validate: validate,
        ),
      ),
    ),
  );
  return key;
}

/// The text the amount field is currently displaying.
String fieldText(WidgetTester tester) =>
    tester.widget<TextField>(find.byType(TextField)).controller!.text;

/// Replace the field's contents, as a paste would.
Future<void> type(WidgetTester tester, String text) async {
  await tester.enterText(find.byType(TextField), text);
  await tester.pump();
}

/// Tap the other-currency line, switching the field's currency.
Future<void> toggleInputCurrency(WidgetTester tester) async {
  await tester.tap(find.byIcon(LxIcons.swapCurrency));
  await tester.pumpAndSettle();
}

/// Tap the field's currency [symbol], opening the currency menu.
Future<void> openInputCurrencyMenu(WidgetTester tester, String symbol) async {
  await tester.tap(find.text(symbol));
  await tester.pumpAndSettle();
}

/// Pick the input currency [code] in the open menu; "BTC" is sats.
Future<void> pickInputCurrency(WidgetTester tester, String code) async {
  await tester.tap(
    find.byWidgetPredicate(
      (widget) => widget is RadioListTile<String> && widget.value == code,
    ),
  );
  await tester.pumpAndSettle();
}

/// The codes the open currency menu lists, in order.
List<String> inputCurrencyCodes(WidgetTester tester) => tester
    .widgetList<RadioListTile<String>>(find.byType(RadioListTile<String>))
    .map((tile) => tile.value)
    .toList();

/// The code the open currency menu marks as current.
String? selectedInputCurrency(WidgetTester tester) => tester
    .widget<RadioGroup<String>>(find.byType(RadioGroup<String>))
    .groupValue;
