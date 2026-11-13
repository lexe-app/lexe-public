/// Extension methods on Dart/Rust FFI types.
library;

import 'package:app_rs_dart/ffi/api.dart'
    show Balance, FiatCurrency, FiatRate, FiatRates, supportedFiatCurrencies;
import 'package:app_rs_dart/ffi/types.dart' show PaymentRail;
import 'package:app_rs_dart/ffi/types.ext.dart';
import 'package:collection/collection.dart';

//
// Balance
//

extension BalanceExt on Balance {
  int maxSendableByRail(final PaymentRail rail) =>
      (rail.isLightning()) ? this.lightningMaxSendableSats : this.onchainSats;
}

//
// FiatRates
//

extension FiatRatesExt on FiatRates {
  FiatRate? findByFiat(String fiatName) =>
      this.rates.firstWhereOrNull((rate) => rate.fiat == fiatName);

  /// The currencies this feed quotes, with their names.
  List<FiatCurrency> currencies() => [
    for (final rate in this.rates) ?fiatCurrencies[rate.fiat],
  ];
}

/// Lexe's supported fiat currencies by code: the names shown for the feed's
/// rates, which the backend serves for exactly these.
final Map<String, FiatCurrency> fiatCurrencies = {
  for (final currency in supportedFiatCurrencies()) currency.code: currency,
};
