"""Python-specific docstring enrichments for the Lexe SDK.

This module overrides the auto-generated UniFFI docstrings with
Python-flavored documentation (Args, Returns, Raises, Examples).

The Rust ``///`` doc comments in ``lib.rs`` are kept clean and
language-agnostic so they can be reused across Swift, Kotlin, and JS.
This file adds the Python-specific layer on top.

Imported by ``__init__.py`` on package load (after ``_preprocess.py``).
"""

import inspect

from . import lexe

# Aliases for local reasoning: the public-facing names after re-export.
from .lexe import BlockingLexeWallet as LexeWallet
from .lexe import AsyncLexeWallet


def _set_method_doc(cls: type, name: str, doc: str) -> None:
    """Set __doc__ on a class method, handling classmethods.

    Accessing ``cls.method`` triggers the descriptor protocol and returns
    a bound ``method`` object whose ``__doc__`` is read-only. We bypass
    this by using ``inspect.getattr_static`` to get the raw descriptor.
    """
    raw = inspect.getattr_static(cls, name)
    if isinstance(raw, classmethod):
        raw.__func__.__doc__ = doc
    else:
        raw.__doc__ = doc

# ================== #
# --- Global API --- #
# ================== #

lexe.default_lexe_data_dir.__doc__ = """\
Returns the default Lexe data directory (``~/.lexe``).

Returns:
    The absolute path to the default data directory.

Raises:
    FfiError: If the home directory cannot be determined.

Example::

    data_dir = default_lexe_data_dir()
    # '/home/user/.lexe'
"""

_set_method_doc(lexe.WalletConfig, "seedphrase_path", """\
Returns the path to the seedphrase file for this environment.

- Mainnet: ``<lexe_data_dir>/seedphrase.txt``
- Other environments: ``<lexe_data_dir>/seedphrase.<env>.txt``

Args:
    lexe_data_dir: Base data directory path. Defaults to ``~/.lexe``.

Returns:
    The absolute path to the seedphrase file.

Example::

    config = WalletConfig.mainnet()
    path = config.seedphrase_path()
    # '/home/user/.lexe/seedphrase.txt'
""")

_set_method_doc(lexe.RootSeed, "read", """\
Reads a root seed from ``~/.lexe/seedphrase[.env].txt``.

Args:
    env_config: The wallet environment config.

Returns:
    The root seed loaded from the file.

Raises:
    SeedFileError.NotFound: If the seedphrase file doesn't exist.
    SeedFileError.ParseError: If the file exists but cannot be parsed.

Example::

    config = WalletConfig.mainnet()
    try:
        seed = RootSeed.read(config)
    except SeedFileError.NotFound:
        seed = RootSeed.from_bytes(os.urandom(32))
""")

_set_method_doc(lexe.RootSeed, "read_from_path", """\
Reads a root seed from a seed file containing either a BIP39 mnemonic or 64
hex characters.

Args:
    path: Absolute path to the seed file.

Returns:
    The root seed loaded from the file.

Raises:
    SeedFileError.NotFound: If the file doesn't exist.
    SeedFileError.ParseError: If the file cannot be parsed.

Example::

    try:
        seed = RootSeed.read_from_path("/home/user/.lexe/seedphrase.txt")
    except SeedFileError.NotFound:
        seed = RootSeed.from_bytes(os.urandom(32))
""")

_set_method_doc(lexe.RootSeed, "write", """\
Writes this root seed's mnemonic to ``~/.lexe/seedphrase[.env].txt``.

Creates parent directories if needed.

Args:
    env_config: The wallet environment config.

Raises:
    SeedFileError.AlreadyExists: If the file already exists.
    SeedFileError.IoError: If the file cannot be written.

Example::

    config = WalletConfig.mainnet()
    seed.write(config)
""")

_set_method_doc(lexe.RootSeed, "write_to_path", """\
Writes this root seed's mnemonic to the given file path.

Creates parent directories if needed.

Args:
    path: Absolute path to write the seedphrase file.

Raises:
    SeedFileError.AlreadyExists: If the file already exists.
    SeedFileError.IoError: If the file cannot be written.

Example::

    seed = RootSeed.from_bytes(os.urandom(32))
    seed.write_to_path("/home/user/.lexe/seedphrase.txt")
""")

_set_method_doc(lexe.RootSeed, "generate", """\
Generate a new random root seed.

Returns:
    A new randomly-generated RootSeed.

Example::

    seed = RootSeed.generate()
""")

_set_method_doc(lexe.RootSeed, "from_mnemonic", """\
Construct a root seed from a BIP39 mnemonic string.

Args:
    mnemonic: Space-separated BIP39 mnemonic words.

Returns:
    The root seed derived from the mnemonic.

Raises:
    FfiError: If the mnemonic is invalid.

Example::

    seed = RootSeed.from_mnemonic("abandon abandon ... about")
""")

_set_method_doc(lexe.RootSeed, "from_bytes", """\
Construct a root seed from raw bytes. The seed must be exactly 32 bytes.

Args:
    seed_bytes: Raw 32-byte seed.

Returns:
    A RootSeed from the given bytes.

Raises:
    FfiError: If the input is not exactly 32 bytes.

Example::

    import os
    seed = RootSeed.from_bytes(os.urandom(32))
""")

_set_method_doc(lexe.RootSeed, "from_hex", """\
Construct a root seed from a 64-character hex string.

Args:
    hex_string: 64-character hex-encoded seed.

Returns:
    A RootSeed from the given hex string.

Raises:
    FfiError: If the hex string is invalid or the wrong length.

Example::

    seed = RootSeed.from_hex("a1b2c3...")
""")

_set_method_doc(lexe.RootSeed, "to_bytes", """\
Return the 32-byte root seed.

Returns:
    The raw seed bytes.
""")

_set_method_doc(lexe.RootSeed, "to_hex", """\
Encode the root secret as a 64-character hex string.

Returns:
    The hex-encoded seed string.
""")

_set_method_doc(lexe.RootSeed, "to_mnemonic", """\
Return this root seed's mnemonic as a space-separated string.

Returns:
    The BIP39 mnemonic string.

Example::

    seed = RootSeed.generate()
    print(seed.to_mnemonic())
""")

_set_method_doc(lexe.RootSeed, "derive_user_pk", """\
Derive the user's public key.

Returns:
    The hex-encoded ed25519 user public key string.

Example::

    seed = RootSeed.generate()
    print(f"User PK: {seed.derive_user_pk()}")
""")

_set_method_doc(lexe.RootSeed, "derive_node_pk", """\
Derive the node public key.

Returns:
    The hex-encoded secp256k1 node public key string.

Example::

    seed = RootSeed.generate()
    print(f"Node PK: {seed.derive_node_pk()}")
""")

_set_method_doc(lexe.RootSeed, "password_encrypt", """\
Encrypt this root seed under the given password.

Args:
    password: The password to encrypt with.

Returns:
    The encrypted seed as bytes.

Raises:
    FfiError: If encryption fails.

Example::

    encrypted = seed.password_encrypt("my-password")
""")

_set_method_doc(lexe.RootSeed, "password_decrypt", """\
Decrypt a password-encrypted root seed.

Args:
    password: The password used to encrypt.
    encrypted: The encrypted seed bytes.

Returns:
    The decrypted RootSeed.

Raises:
    FfiError: If decryption fails (wrong password or corrupted data).

Example::

    encrypted = seed.password_encrypt("my-password")
    decrypted = RootSeed.password_decrypt("my-password", encrypted)
""")

lexe.init_logger.__doc__ = """\
Initialize the Lexe logger with the given default log level.

Call once at startup to enable logging.

Args:
    default_level: Log level string. One of
        ``"trace"``, ``"debug"``, ``"info"``, ``"warn"``, ``"error"``.
        Defaults to ``"info"``.

Example::

    init_logger()
"""


# ===================== #
# --- Configuration --- #
# ===================== #

lexe.DeployEnv.__doc__ = """\
Deployment environment for a wallet.

- **DEV** -- Development environment (local regtest).
- **STAGING** -- Staging environment (testnet).
- **PROD** -- Production environment (mainnet).
"""

lexe.Network.__doc__ = """\
Bitcoin network to use.

- **MAINNET** -- Bitcoin mainnet.
- **TESTNET3** -- Bitcoin testnet3.
- **TESTNET4** -- Bitcoin testnet4.
- **SIGNET** -- Bitcoin signet.
- **REGTEST** -- Bitcoin regtest (local development).
"""

lexe.WalletConfig.__doc__ = """\
Configuration for a wallet environment.

Use the factory constructors to create configs for standard environments.

Example::

    # Production (mainnet)
    config = WalletConfig.mainnet()

    # Staging (testnet)
    config = WalletConfig.testnet3()

    # Local development (regtest)
    config = WalletConfig.regtest()
    config = WalletConfig.regtest(use_sgx=True, gateway_url="http://localhost:8080")
"""

_set_method_doc(lexe.WalletConfig, "mainnet", """\
Create a config for mainnet (production).

Returns:
    A WalletConfig for the mainnet environment.
""")

_set_method_doc(lexe.WalletConfig, "testnet3", """\
Create a config for testnet3 (staging).

Returns:
    A WalletConfig for the testnet3 environment.
""")

_set_method_doc(lexe.WalletConfig, "regtest", """\
Create a config for regtest (local development).

Args:
    use_sgx: Whether SGX is enabled. Defaults to ``False``.
    gateway_url: Gateway URL override, or ``None`` for default.

Returns:
    A WalletConfig for the regtest environment.
""")

_set_method_doc(lexe.WalletConfig, "deploy_env", """\
Get the configured deployment environment.

Returns:
    The :class:`DeployEnv` for this config.
""")

_set_method_doc(lexe.WalletConfig, "network", """\
Get the configured Bitcoin network.

Returns:
    The :class:`Network` for this config.
""")

_set_method_doc(lexe.WalletConfig, "use_sgx", """\
Whether SGX is enabled for this config.

Returns:
    ``True`` if SGX is enabled, ``False`` otherwise.
""")

_set_method_doc(lexe.WalletConfig, "gateway_url", """\
Get the gateway URL for this environment.

Returns:
    The gateway URL string, or ``None`` if using the default.
""")

# =================== #
# --- Credentials --- #
# =================== #

lexe.RootSeed.__doc__ = """\
The secret root seed for deriving all user keys and credentials.

Create with :meth:`RootSeed.generate`, from raw bytes with
:meth:`RootSeed.from_bytes`, or load from a file with :meth:`RootSeed.read`
or :meth:`RootSeed.read_from_path`.

Example::

    # Generate a new random seed
    seed = RootSeed.generate()

    # Or create from raw bytes
    import os
    seed = RootSeed.from_bytes(os.urandom(32))

    # Or load from the default seedphrase path for this environment
    config = WalletConfig.mainnet()
    seed = RootSeed.read(config)

    # Or load from a specific file path
    seed = RootSeed.read_from_path("/home/user/.lexe/seedphrase.txt")
"""

lexe.ClientCredentials.__doc__ = """\
Scoped and revocable credentials for controlling a Lexe user node.

These are useful when you want node access without exposing the user's
:class:`RootSeed`, which is irrevocable.
Wrap into :class:`Credentials` to use with wallet constructors.

Methods:
    from_string(s): Parse credentials from a portable string.
    export_string(): Export credentials as a portable string
        (round-trips with ``from_string``).
"""

lexe.Credentials.__doc__ = """\
Authentication credentials for a Lexe user node.

Create from a :class:`RootSeed` or :class:`ClientCredentials`, then pass
to wallet constructors and :meth:`~LexeWallet.provision`.

Example::

    # From a root seed
    creds = Credentials.from_root_seed(seed)

    # From client credentials
    cc = ClientCredentials.from_string(token_string)
    creds = Credentials.from_client_credentials(cc)

    # Use with wallet constructors
    wallet = LexeWallet.load_or_fresh(config, creds)
    wallet.provision(creds)
"""

# ================= #
# --- Node Info --- #
# ================= #

lexe.NodeInfo.__doc__ = """\
Information about a Lexe Lightning node.

Attributes:
    version: Node's current semver version, e.g. ``"0.6.9"``.
    measurement: Hex-encoded SGX measurement of the current node.
    user_pk: Hex-encoded ed25519 user public key.
    node_pk: Hex-encoded secp256k1 node public key ("node_id").
    balance_sats: Total balance in sats (Lightning + on-chain).
    lightning_balance_sats: Total Lightning balance in sats.
    lightning_sendable_balance_sats: Estimated Lightning sendable balance in sats.
    lightning_max_sendable_balance_sats: Maximum Lightning sendable balance in sats.
    onchain_balance_sats: Total on-chain balance in sats (includes unconfirmed).
    onchain_trusted_balance_sats: Trusted on-chain balance in sats.
    num_channels: Total number of Lightning channels.
    num_usable_channels: Number of usable Lightning channels.
"""

# ========================= #
# --- LexeWallet (sync) --- #
# ========================= #

LexeWallet.__doc__ = """\
Synchronous wallet handle for interacting with a Lexe Lightning node.

For async usage, use :class:`AsyncLexeWallet`.

Create a wallet using one of the constructors:

- :meth:`load` -- Load from existing local state.
- :meth:`fresh` -- Create fresh local state (deletes existing).
- :meth:`load_or_fresh` -- Load or create if none exists.

Then call :meth:`signup` and :meth:`provision` before using payment methods.

Example::

    config = WalletConfig.mainnet()
    seed = RootSeed.read(config)  # Raises SeedFileError.NotFound if missing
    creds = Credentials.from_root_seed(seed)

    wallet = LexeWallet.load_or_fresh(config, creds)
    wallet.signup(seed)
    wallet.provision(creds)

    info = wallet.node_info()
    print(f"Balance: {info.balance_sats} sats")
"""

_set_method_doc(LexeWallet, "fresh", """\
Create a fresh wallet, deleting any existing local state for this user.

Data for other users and environments is not affected.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    A new LexeWallet instance.

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(LexeWallet, "load", """\
Load an existing wallet from local state.

Raises :class:`LoadWalletError.NotFound` if no local data exists.
Use :meth:`LexeWallet.fresh` to create local state.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    The loaded LexeWallet instance.

Raises:
    LoadWalletError.NotFound: If no local data exists.
    LoadWalletError.LoadFailed: If local data is corrupted.

Example::

    try:
        wallet = LexeWallet.load(config, creds)
    except LoadWalletError.NotFound:
        wallet = LexeWallet.fresh(config, creds)
""")

_set_method_doc(LexeWallet, "load_or_fresh", """\
Load an existing wallet, or create a fresh one if none exists.
If you are authenticating with client credentials, this is generally
what you want to use.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    A LexeWallet instance (loaded or newly created).

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(LexeWallet, "without_db", """\
Create a wallet without local persistence.

Node operations (invoices, payments, node info) work normally.
Local payment cache operations (:meth:`sync_payments`,
:meth:`list_payments`, :meth:`clear_payments`) are not available and
raise if called.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).

Returns:
    A LexeWallet instance without local persistence.

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(LexeWallet, "user_pk", """\
Get the user's hex-encoded public key.

Returns:
    The hex-encoded ed25519 user public key string.

Example::

    print(f"User PK: {wallet.user_pk}")
""")

_set_method_doc(LexeWallet, "signup", """\
Register this user with Lexe and provision their node.

Call after creating the wallet for the first time. Idempotent:
calling again for an already-signed-up user is safe.

.. important::

    After signup, persist the user's root seed!
    Without it, users lose access to their funds permanently.

Args:
    root_seed: The user's root seed.
    partner_pk: Optional hex-encoded user public key of your
        company account. Set to earn a share of fees.

Raises:
    FfiError: If signup or provisioning fails.

Example::

    wallet.signup(seed)
    seed.write(config)  # Persist seed after signup!
""")

_set_method_doc(LexeWallet, "provision", """\
Ensures the wallet is provisioned to all recent trusted releases.

Call every time the wallet is loaded to keep the node running
the most up-to-date enclave software.

Args:
    credentials: Authentication credentials (see :class:`Credentials`).

Raises:
    FfiError: If provisioning fails.

Example::

    wallet = LexeWallet.load_or_fresh(config, creds)
    wallet.provision(creds)
""")

_set_method_doc(LexeWallet, "node_info", """\
Get information about the node (balance, channels, version).

Returns:
    A :class:`NodeInfo` with the node's current state.

Raises:
    FfiError: If the node is unreachable.

Example::

    info = wallet.node_info()
    print(f"Balance: {info.balance_sats} sats")
    print(f"Channels: {info.num_usable_channels}/{info.num_channels}")
""")

_set_method_doc(LexeWallet, "analyze", """\
Analyze a Bitcoin or Lightning payment string.

Returns the routes found (as ``AnalyzeResponse``). ``payables`` holds outbound
payment routes, sorted from most to least recommended; each ``PayableDetails``
includes the payable string, parsed :class:`PaymentMethod`, amount constraints,
description, and expiration. ``claimables`` holds inbound claim routes (e.g.
LNURL-withdraw); each :class:`ClaimableDetails` includes the claimable string,
parsed :class:`ClaimMethod`, description, and amount constraints.

Supported encodings:

- BIP 321 URI: ``bitcoin:bc1...``
- Lightning URI: ``lightning:ln...``
- BOLT 11 invoice: ``lnbc1...``
- BOLT 12 offer: ``lno1...``
- Onchain bitcoin address: ``bc1...``
- Human Bitcoin Address: ``₿username@lexe.app``
- Lightning Address: ``username@lexe.app``
- LNURL: ``lnurl1...`` or ``lnurlp://domain.com/path``
- Lexe link: ``https://lexe.app/pay?to=...`` or ``lexe:...``

Within the encodings, the following payment methods are supported:

- BOLT 11 invoice
- BOLT 12 offer
- Bitcoin address
- Lightning Address
- LNURL-pay

And the following claim methods are supported:

- LNURL-withdraw

Args:
    payable: The string-encoded payment method.

Returns:
    An :class:`AnalyzeResponse` with ``payables`` (outbound payment routes,
    sorted from most to least recommended) and ``claimables`` (inbound claim
    routes, e.g. LNURL-withdraw).

Raises:
    FfiError: If no valid payment methods were found.

Example::

    resp = wallet.analyze("username@lexe.app")
    details = resp.payables[0]
    print(details.payable)         # "https://lexe.app/.well-known/lnurlp/satoshi"
    print(details.method)          # PaymentMethod.LNURL_PAY(...)
    print(details.min_amount_sats) # minimum payable amount
    print(details.max_amount_sats) # maximum payable amount
""")

_set_method_doc(LexeWallet, "pay", """\
Pay any string which encodes a Bitcoin or Lightning payment method.

If there are multiple encoded payment methods, the best recommended one is
chosen. For finer control, use :meth:`analyze` first, then call the
specific pay method (:meth:`pay_invoice`, :meth:`pay_offer`, etc.).

Supported encodings:

- BIP 321 URI: ``bitcoin:bc1...``
- Lightning URI: ``lightning:ln...``
- BOLT 11 invoice: ``lnbc1...``
- BOLT 12 offer: ``lno1...``
- Onchain bitcoin address: ``bc1...``
- Human Bitcoin Address: ``₿username@lexe.app``
- Lightning Address: ``username@lexe.app``
- LNURL: ``lnurl1...`` or ``lnurlp://domain.com/path``
- Lexe link: ``https://lexe.app/pay?to=...`` or ``lexe:...``

Args:
    payable: The string to pay.
    amount_sats: Amount in satoshis to pay. Required if the payable has no
        encoded amount. If both the payable and ``amount_sats`` specify an
        amount, they must match. For LNURL payables, the amount must fall
        within the receiver's minimum and maximum range.
    message: Optional message to the recipient (BOLT12 offers, LNURL).
    personal_note: Optional personal note (not visible to recipient).
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, Lightning payments limit routing fees to
        100 sats + 1% of the amount, and on-chain payments have no limit.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal state
    (completed or failed). Exception: onchain sends return immediately with the
    payment still in a pending state, since on-chain confirmation takes ~1 hour.

Raises:
    FfiError: If the payable string is invalid, the amount is missing or
        out of range, or payment initiation fails.

Example::

    payment = wallet.pay("username@lexe.app", amount_sats=1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(LexeWallet, "create_invoice", """\
Create a BOLT 11 Lightning invoice.

Args:
    expiration_secs: Invoice expiration duration in seconds (e.g. ``3600``
        for 1 hour), or ``None`` for a default of ``86400`` (1 day).
        Max: ``604800`` (1 week).
    amount_sats: Amount in satoshis, or ``None`` for an amountless invoice.
    description: Optional description shown to the payer.
    description_hash: Hex-encoded SHA-256 hash (64 chars) to encode as the
        invoice's description hash, as required by e.g. LNURL-pay (LUD-06),
        Nostr zaps (NIP-57), and x402.
        Mutually exclusive with ``description``.
    personal_note: Optional personal note (not visible to the payer).
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm).
        Must be set if ``partner_pk`` is set.
    partner_base_fee_sats: Partner base fee in satoshis. If set,
        ``amount_sats`` must also be set.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The payer will not see it. If
        provided, it must be at most 4096 bytes.

Returns:
    A :class:`CreateInvoiceResponse` with the invoice string and metadata.

Raises:
    FfiError: If the node is offline or the request fails.

Example::

    resp = wallet.create_invoice(3600, 1000, "Coffee")
    print(resp.invoice)      # BOLT 11 invoice string
    print(resp.amount_sats)  # 1000
""")

_set_method_doc(LexeWallet, "pay_invoice", """\
Pay a BOLT 11 Lightning invoice.

Idempotency: retries with the same invoice payment hash will return
the existing payment, even if it failed.

Args:
    invoice: BOLT 11 invoice string to pay.
    fallback_amount_sats: Required if the invoice has no amount encoded.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm),
        paid on top of the routing fees.
    partner_base_fee_sats: Partner base fee in satoshis, paid on top of the
        routing fees.
    lud12_comment: A LUD-12 comment the caller already sent when requesting
        this invoice over LNURL-pay. Stored with the payment as its
        ``message``; nothing is sent to the recipient. If provided, it must
        be non-empty and <= 200 chars / 512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the invoice is invalid or payment initiation fails.

Example::

    payment = wallet.pay_invoice(bolt11_string)
    print(f"Payment {payment.status}")
""")

_set_method_doc(LexeWallet, "create_offer", """\
Create a BOLT 12 offer to receive Lightning payments.

Unlike invoices, offers are reusable: multiple payments can be made to
it, including from multiple payers.

Args:
    description: Optional description shown to the sender when they scan
        the offer. If provided, it must be non-empty and no longer than
        200 chars / 512 UTF-8 bytes.
    min_amount_sats: Optional minimum payment amount in satoshis.
    expiration_secs: Optional expiration time in seconds from now.

Returns:
    A :class:`CreateOfferResponse` with the BOLT 12 offer string.

Raises:
    FfiError: If the node is offline or the request fails.

Example::

    resp = wallet.create_offer(description="Donations")
    print(resp.offer)  # BOLT 12 offer string
""")

_set_method_doc(LexeWallet, "pay_offer", """\
Pay a BOLT 12 offer over Lightning.

Idempotency: retries with the same ``client_payment_id`` will return the
existing payment, even if it failed.

Args:
    offer: BOLT 12 offer string to pay.
    amount_sats: Amount to pay in satoshis.
    message: Optional message visible to the receiver.
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    client_payment_id: An optional client-generated ID that also serves as an
        idempotency key (see :class:`ClientPaymentId`).
        Use a fresh ID for each new payment. Reuse the same ID for retries.
        If ``None``, each ``pay_offer`` will generate a random ID. Separate
        calls will not be idempotent.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the offer is invalid or payment initiation fails.

Example::

    client_payment_id = ClientPaymentId.generate()
    payment = wallet.pay_offer(
        bolt12_offer, 1000, client_payment_id=client_payment_id,
    )
    print(f"Payment {payment.status}")
""")

_set_method_doc(LexeWallet, "get_next_unused_address", """\
Get an unused Bitcoin address which can be used to receive on-chain funds.

Returns an address with no payments to it as of the node's latest sync.
Repeated calls return the same address until a payment is detected, so the
address may have been previously issued to a different caller. Sending to it
thus carries a small chance of address reuse.

The upside, however, is that the node can afford to sync and check for
payments to this address indefinitely. This method is thus suitable for
peer-to-peer payments or as a possibly-reused deposit address.

Returns:
    A :class:`GetNextUnusedAddressResponse` with the Bitcoin address.

Example::

    resp = wallet.get_next_unused_address()
    print(f"Deposit address: {resp.address}")
""")

_set_method_doc(LexeWallet, "get_exclusive_address", """\
Get an exclusive Bitcoin address which can be used to receive on-chain funds.

Every call returns a new address which has never been issued before, to this or
any other client of this wallet, and never will be again. A payment to it can
thus be attributed to exactly one caller, which suits per-invoice receives, e.g.
a payment gateway issuing one address per invoice, or a service giving each
customer their own deposit address.

The node does not watch exclusive addresses for incoming payments. Funds sent to
one are detected only when you call ``check_address``, so poll it for as long as
you still expect a payment.

If you only want to avoid address reuse, or to receive a one-off payment, use
``get_next_unused_address`` instead. It rotates after each payment, and the node
watches it indefinitely.

Returns:
    A :class:`GetExclusiveAddressResponse` with the Bitcoin address.

Example::

    resp = wallet.get_exclusive_address()
    print(f"Invoice address: {resp.address}")
""")

_set_method_doc(LexeWallet, "check_address", """\
Check an address from ``get_exclusive_address`` for new payments, which the
node does not otherwise detect. Records any payments to the address, then
returns those that are unconfirmed, or confirmed at or after the previous
check's block height (on the first check, all of them). A payment can thus be
returned more than once.

Args:
    address: The address to check.

Returns:
    A :class:`CheckAddressResponse` with the payments received at the address.

Example::

    resp = wallet.check_address(address)
    for p in resp.payments:
        print(f"Payment received: {p.index}")
""")

_set_method_doc(LexeWallet, "pay_onchain", """\
Send Bitcoin on-chain to the given address.

Idempotency: retries with the same ``client_payment_id`` will return the
existing payment, even if it failed.

Args:
    address: Bitcoin address to send to.
    amount_sats: Amount to send in satoshis.
    priority: Optional :class:`ConfirmationPriority` controlling how quickly
        the transaction should confirm. A higher priority pays a higher
        on-chain fee. Defaults to ``NORMAL``.
    client_payment_id: An optional client-generated ID that also serves as an
        idempotency key (see :class:`ClientPaymentId`).
        Use a fresh ID for each new payment. Reuse the same ID for retries.
        If ``None``, each ``pay_onchain`` will generate a random ID. Separate
        calls will not be idempotent.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in on-chain fees. The send
        fails if the fee at the chosen ``priority`` exceeds this limit. If
        ``None``, there is no limit.

Returns:
    The resulting :class:`Payment`, returned without waiting for confirmations.
    On-chain sends finalize after 6 confirmations (~1 hour); use
    :meth:`wait_for_payment` to await it.

Raises:
    FfiError: If the address is invalid or payment initiation fails.

Example::

    client_payment_id = ClientPaymentId.generate()
    payment = wallet.pay_onchain(
        "bc1q...", 10_000, client_payment_id=client_payment_id,
    )
    print(f"Broadcast {payment.txid}")
""")

_set_method_doc(LexeWallet, "pay_onchain_preflight", """\
Preflight an on-chain send: validate the address and amount and estimate the
fee at every priority, without sending.

Send via :meth:`pay_onchain` with the chosen priority.

Args:
    address: Bitcoin address to send to.
    amount_sats: Amount to send in satoshis.
    client_payment_id: The :class:`ClientPaymentId` the send will use, if
        known. A preflight for an ID that was already sent is rejected.
    fee_limit_sats: The fee limit the send will use, if any. The preflight
        fails if the normal or background fee exceeds it.

Returns:
    A :class:`PayOnchainPreflightResponse` with the fee at each priority.

Raises:
    FfiError: If the address or amount is invalid, or fee estimation fails.

Example::

    resp = wallet.pay_onchain_preflight("bc1q...", 10_000)
    print(f"Normal fee: {resp.normal_fees_sats} sats")
""")

_set_method_doc(LexeWallet, "pay_lnurl", """\
Pay an LNURL via the ``payRequest`` flow.

Use :meth:`analyze` to get the associated :class:`LnurlPayRequest`, which
contains information on amount constraints, message length limits, and more.

``pay_lnurl`` is not currently idempotent. Each call will fetch and pay a
different invoice.

Args:
    lnurl: LNURL string to pay to.
    amount_sats: Amount to pay in satoshis. If the LNURL endpoint specifies a
        minimum or maximum amount, this value must satisfy those limits.
    message: Optional message visible to the recipient. It is only sent if the
        LNURL endpoint supports it, and is truncated to the endpoint's length
        limit if needed.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm),
        paid on top of the routing fees.
    partner_base_fee_sats: Partner base fee in satoshis, paid on top of the
        routing fees.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the LNURL is invalid or payment initiation fails.

Example::

    payment = wallet.pay_lnurl(lnurl_string, 1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(LexeWallet, "withdraw_lnurl", """\
Withdraw an LNURL via the ``withdrawRequest`` flow.

Use :meth:`analyze` to get the associated :class:`LnurlWithdrawRequest`, which
contains information on amount constraints, default description, and more.

Args:
    lnurl: LNURL string to withdraw from.
    amount_sats: Optional amount to withdraw in satoshis. Must satisfy the
        minimum and maximum limits set by the LNURL endpoint. If ``None``, the
        maximum amount is withdrawn.
    description: Optional description encoded into the withdrawal invoice and
        visible to the LNURL endpoint. If ``None``, the description specified by
        the LNURL endpoint (if any) is used.
    personal_note: Optional private note (not visible to the LNURL endpoint).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this withdrawal, returned
        as-is in ``Payment.metadata``. The LNURL endpoint will not see it. If
        provided, it must be at most 4096 bytes.

Returns:
    The resulting :class:`Payment`, returned once the withdrawal reaches a
    terminal state (completed or failed).

Raises:
    FfiError: If the LNURL is invalid or initiating the withdrawal fails.

Example::

    payment = wallet.withdraw_lnurl(lnurl_string, 1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(LexeWallet, "buy_with_cash_app", """\
Buy Bitcoin with Cash App.

Given an amount of Bitcoin that the user wants to buy, returns a Cash App URL
that you can redirect your user to complete the purchase. Cash App buys are
instant and land directly into Lexe wallet.

Args:
    amount_sats: Amount of Bitcoin to buy in satoshis. Must be at least 5000.

Returns:
    A :class:`CashAppBuyResponse` whose ``redirect_url`` you should send your
    user to, to complete the purchase. For the smoothest experience, encourage
    them to open it on a device where Cash App is already set up.

Raises:
    FfiError: If the amount is below the minimum or the request fails.

Example::

    resp = wallet.buy_with_cash_app(5000)
    print(resp.redirect_url)  # Redirect your user here
""")

_set_method_doc(LexeWallet, "get_human_bitcoin_address", """\
Get the user's Human Bitcoin Address.

The Human Bitcoin Address (BIP 353), e.g. ``₿username@lexe.app``, is a
human-readable address which others can pay to send Bitcoin to this wallet.
It also works as a Lightning Address (``username@lexe.app``) for senders which
support LNURL but not BIP 353.

Returns:
    A :class:`GetHumanBitcoinAddressResponse` with the Human Bitcoin Address,
    the Lightning Address, the BOLT 12 offer that the address resolves to,
    and whether the username can currently be changed.

Raises:
    FfiError: If the request fails.

Example::

    resp = wallet.get_human_bitcoin_address()
    print(resp.human_bitcoin_address)
""")

_set_method_doc(LexeWallet, "update_human_bitcoin_address", """\
Claim or update the user's custom Human Bitcoin Address.

Sets this wallet's Human Bitcoin Address to ``₿{username}@lexe.app`` and its
Lightning Address to ``{username}@lexe.app``. Usernames must be 6 to 24
characters of lowercase alphanumerics and hyphens, and must not start with,
end with, or contain consecutive hyphens.

Claiming requires a total wallet balance of at least 10000 sats. Once claimed,
the username can be changed for 24 hours, then is frozen for 90 days.

Args:
    username: The username to claim, e.g. ``"username"`` for
        ``₿username@lexe.app``.

Returns:
    A :class:`GetHumanBitcoinAddressResponse` with the new Human Bitcoin
    Address, the Lightning Address, the BOLT 12 offer that the address
    resolves to, and whether the username can currently be changed.

Raises:
    FfiError: If the username is invalid or taken, the wallet balance is
        below the minimum, or the username is frozen.

Example::

    resp = wallet.update_human_bitcoin_address("username")
    print(resp.human_bitcoin_address)
""")

_set_method_doc(LexeWallet, "create_payer_proof", """\
Create a proof that you paid a BOLT 12 offer.

The returned proof (``lnp1...``) proves to any third party that the offer's
invoice was paid. A proof always carries the payer id, payment hash, payee
node id, signature, and invoice features (if present); ``disclosures`` names
which of the invoice's remaining fields to reveal on top of those.

Args:
    index: The index of the payment to prove. Must be a completed outbound
        offer payment.
    disclosures: A :class:`PayerProofDisclosures` naming which of the paid
        invoice's optional fields to disclose. By default, discloses
        ``offer_description``, ``invreq_payer_note``, ``invoice_amount``, and
        ``invoice_created_at``.
    proof_note: An optional note bound to the proof, readable by anyone the
        proof is shown to. If provided, must be non-empty and no longer than
        200 chars / 512 UTF-8 bytes.

Returns:
    A :class:`CreatePayerProofResponse` with the bech32-encoded proof.

Raises:
    FfiError: If the payment is not a completed outbound offer payment, the
        proof note is invalid, or a requested TLV type cannot be disclosed.

Example::

    resp = wallet.create_payer_proof(
        payment.index,
        disclosures=PayerProofDisclosures(invoice_amount=True),
        proof_note="3f9a2c8e1b7d40561a0e",
    )
    print(resp.proof)
""")

_set_method_doc(LexeWallet, "sync_payments", """\
Sync payments from the user node to the local payments cache.

Call periodically to keep local payment data up to date.

Returns:
    A :class:`PaymentSyncSummary`. Callers can use this to determine if there
    are new/updated payments after the sync.

Raises:
    FfiError: If the node is unreachable.

Example::

    summary = wallet.sync_payments()
    print(f"New: {summary.num_new}, Updated: {summary.num_updated}")
    print(f"Latest payment updated index: {summary.latest_updated_index}")
""")

_set_method_doc(LexeWallet, "list_payments", """\
List payments from local storage with cursor-based pagination.

Reads from the local database only (no network calls).
Use :meth:`sync_payments` to fetch the latest data from the node
if needed.

Args:
    filter: Which payments to include:
        :attr:`PaymentFilter.ALL`,
        :attr:`PaymentFilter.PENDING`,
        :attr:`PaymentFilter.COMPLETED`,
        :attr:`PaymentFilter.FAILED`, or
        :attr:`PaymentFilter.FINALIZED` (completed or failed).
    order: Sort order (:attr:`Order.DESC` or :attr:`Order.ASC`).
        Defaults to ``DESC`` (newest first).
    limit: Maximum number of payments to return. Defaults to ``100``.
    after: Pagination cursor. Pass ``next_index`` from a previous
        response to get the next page. Defaults to ``None`` (first page).

Returns:
    A :class:`ListPaymentsResponse` with payments and a ``next_index``
    cursor for fetching the next page (``None`` if no more results).

Raises:
    FfiError: If ``after`` is not a valid payment index string.

Example::

    wallet.sync_payments()

    # First page
    resp = wallet.list_payments(PaymentFilter.ALL)
    for p in resp.payments:
        print(f"{p.index}: {p.amount_sats} sats ({p.status})")

    # Next page
    if resp.next_index is not None:
        resp = wallet.list_payments(PaymentFilter.ALL, after=resp.next_index)
""")

_set_method_doc(LexeWallet, "clear_payments", """\
Clear all locally cached payment data for this wallet.

Clears the local payment cache only. Remote data on the node is
not affected. Call :meth:`sync_payments` to re-populate.

Raises:
    FfiError: If the local database cannot be cleared.
""")

_set_method_doc(LexeWallet, "wait_for_payment", """\
Wait for a payment to reach a terminal state (completed or failed)
and return the payment information.

Blocks until the payment finalizes or the timeout is reached.
A ``None`` timeout waits indefinitely.

Args:
    index: Payment index string.
    timeout_secs: Maximum wait time in seconds. Waits indefinitely if
        omitted.

Returns:
    The finalized :class:`Payment`.

Raises:
    FfiError: If the timeout is exceeded or the node is unreachable.

Example::

    resp = wallet.create_invoice(amount_sats=1000)
    # Wait until someone pays the invoice (or it expires / fails).
    payment = wallet.wait_for_payment(resp.index)
    assert payment.status in (PaymentStatus.COMPLETED, PaymentStatus.FAILED)
""")

_set_method_doc(LexeWallet, "wait_for_next_payment", """\
Wait until a payment is updated later than ``start_index``, then return it.

Useful for tailing payment updates one-by-one.

Handling should be idempotent: the same payment is returned again each time
it is updated. If your handling of an update fails, resuming from the same
``start_index`` will eventually yield that payment again.

Args:
    start_index: Only return a payment updated later than this index. Pass
        the previous response's ``next_start_index`` to keep tailing. If
        ``None``, waits for the next update unseen by either the wallet DB
        (if persistence enabled) or the user node (if persistence disabled).
    timeout_secs: Maximum wait time in seconds. Waits indefinitely if
        omitted.

Returns:
    A :class:`WaitForNextPaymentResponse` holding the updated ``payment``
    and the ``next_start_index`` to resume from.

Raises:
    FfiError: If the timeout is exceeded or the node is unreachable.

Example::

    # Tail payment updates as they arrive.
    start_index = None
    while True:
        resp = wallet.wait_for_next_payment(start_index=start_index)
        handle(resp.payment)
        start_index = resp.next_start_index
""")

_set_method_doc(LexeWallet, "get_payment", """\
Get a specific payment by its index.

Args:
    index: Payment index string
        (format: ``<created_at_ms>-<payment_id>``).

Returns:
    The :class:`Payment`, or ``None`` if not found locally.

Raises:
    FfiError: If the index is malformed or the request fails.
""")

_set_method_doc(LexeWallet, "get_payment_by_id", """\
Get a specific payment by its id.

Args:
    id: The part of the payment's ``index`` (or updated index) after the
        ``-``, e.g. ``ln_<payment_hash>`` for a BOLT 11 invoice payment or
        ``fs_<client_payment_id>`` for a BOLT 12 offer send.

Returns:
    The :class:`Payment`, or ``None`` if not found locally.

Raises:
    FfiError: If the id is malformed or the request fails.
""")

_set_method_doc(LexeWallet, "get_updated_payments", """\
Get a batch of payments in ascending ``updated_at`` order, starting from
a given ``updated_at`` index.

Useful for tailing / syncing payment updates as they occur. Fetches directly
from the user node (does not read from or write to the local payments cache).

Args:
    start_index: The cursor at which the results should start, exclusive.
        If ``None``, starts from the oldest-updated payment, inclusive.
    limit: Maximum number of payments to return. If ``None``, there is no
        limit, though wallets without persistence are capped at 100.

Returns:
    A :class:`GetUpdatedPaymentsResponse` with the updated payments and
    an ``updated_index`` cursor for fetching the next page.

Raises:
    FfiError: If ``start_index`` is malformed or the request fails.

Example::

    resp = wallet.get_updated_payments()
    for p in resp.payments:
        print(f"{p.index}: {p.status}")

    # Next page
    if resp.updated_index is not None:
        resp = wallet.get_updated_payments(start_index=resp.updated_index)
""")

_set_method_doc(LexeWallet, "update_personal_note", """\
Update a payment's personal note.

Call :meth:`sync_payments` first so the payment exists locally.

Args:
    index: Payment index string.
    personal_note: New personal note text, or ``None`` to clear.
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.

Raises:
    FfiError: If the payment doesn't exist locally.
""")

_set_method_doc(LexeWallet, "cancel_payment", """\
Cancel an inbound invoice payment. Idempotent.

Args:
    index: Payment index string.

Raises:
    FfiError: If the payment doesn't exist or cannot be canceled.

Example::

    wallet.cancel_payment(payment_index)
""")

_set_method_doc(LexeWallet, "list_channels", """\
List this node's Lightning channels.

All of this node's Lightning channels are connected to the Lexe LSP.

Returns:
    A list of :class:`ChannelDetails`.

Raises:
    FfiError: If the node is unreachable.

Example::

    for channel in wallet.list_channels():
        print(f"{channel.channel_id}: {channel.our_balance_sats} sats")
""")

_set_method_doc(LexeWallet, "open_channel", """\
Open a Lightning channel from this node to Lexe's LSP.

Args:
    value_sats: The value of the channel to open, in satoshis.
    user_channel_id: An optional idempotency key, serialized as a 32-character
        hex string (16 bytes). Retrying with the same id won't open a duplicate
        channel. A random id is generated if omitted.

Returns:
    An :class:`OpenChannelResponse` with the ids of the newly opened channel.

Raises:
    FfiError: If the channel could not be opened.

Example::

    resp = wallet.open_channel(value_sats=100_000)
    print(f"Opened channel: {resp.channel_id}")
""")

_set_method_doc(LexeWallet, "close_channel", """\
Close a Lightning channel.

Args:
    channel_id: The id of the channel to close, serialized as a 64-character hex
        string (32 bytes).

Raises:
    FfiError: If the channel could not be closed.

Example::

    wallet.close_channel(channel_id)
""")

_set_method_doc(LexeWallet, "client_info", """\
Get info about the credentials associated with this :class:`LexeWallet`.

Includes granted scopes and permissions, expiration, etc.

Returns:
    A :class:`GetClientInfoResponse` describing this wallet's credentials.

Raises:
    FfiError: If the request fails.

Example::

    info = wallet.client_info()
    print(f"{info.kind}: {info.scopes}")
""")

_set_method_doc(LexeWallet, "list_clients", """\
List the clients authorized to control this node.

Revoked and expired clients are not included.

Returns:
    A dict mapping each client's hex-encoded public key to its
    :class:`ClientInfo`.

Raises:
    FfiError: If the request fails.

Example::

    for pk, client in wallet.list_clients().items():
        print(f"{pk}: {client.label}")
""")

_set_method_doc(LexeWallet, "create_client", """\
Create a new client authorized to control this node.

The returned credentials grant the access selected via ``scopes`` and
``permissions`` without exposing the root seed, and can be revoked at any time
with :meth:`revoke_client`.

Args:
    scopes: Permission scopes to grant (e.g. ``[Scope.READ]``). At least one
        scope or explicit permission is required.
    expires_at_ms: The client's expiration (ms since UNIX epoch), or
        ``None`` for a client that never expires. Use carefully!
    label: An optional label of at most 64 UTF-8 bytes.
    permissions: Optional explicit permission ids beyond ``scopes``.
        Permission ids are unstable and may be renamed; prefer ``scopes``.
    budget_limit: The client's spending limit, including fees, denominated
        in ``budget_currency``, as a decimal string. ``None`` means no
        spending limit.
    budget_currency: ``"sats"``, or an uppercase ISO 4217 code like ``"USD"``.
    budget_reset_interval: How often the limit resets, at the start of the
        next day, week, month, or year. ``None`` applies the limit to the
        client's total spending.
    budget_interval_count: The number of days, weeks, months, or years
        between resets. Defaults to 1.
    budget_utc_offset_mins: The timezone the resets are computed in, as a UTC
        offset in minutes. Defaults to this machine's timezone.

Returns:
    A :class:`CreateClientResponse` with the new client's public key and
    credentials.

Raises:
    FfiError: If the budget arguments are invalid or the request fails.

Example::

    # Pass expires_at_ms=None to opt into a never-expiring client.
    resp = wallet.create_client([Scope.FULL], expires_at_ms=None, label="my-server")
    # Store the credentials somewhere safe; reload later with
    # ClientCredentials.from_string(...).
    creds_str = resp.client_credentials.export_string()

    # A spending client limited to 20 USD per month. The limit first resets
    # at the start of next month, in this machine's timezone.
    resp = wallet.create_client(
        [Scope.SPEND],
        expires_at_ms=None,
        budget_limit="20",
        budget_currency="USD",
        budget_reset_interval=BudgetResetInterval.MONTHLY,
    )

""")

_set_method_doc(LexeWallet, "update_client", """\
Update a client's label, expiration, scopes, permissions, or budget.

If either ``scopes`` or ``permissions`` is provided, together they replace
the client's complete grant; an omitted set is treated as empty. The resulting
grant must contain at least one scope or permission.

Args:
    client_pk: Hex-encoded public key of the client to update.
    label: A new label, or ``None`` to leave it unchanged.
    clear_label: Remove the client's label. Conflicts with ``label``.
    expires_at_ms: A new expiration (ms since UNIX epoch), or ``None`` to
        leave it unchanged.
    clear_expiration: Clear the client's expiration, so it never expires.
        Use carefully! Conflicts with ``expires_at_ms``.
    scopes: Replacement permission scopes, or ``None`` to leave the grant
        unchanged when ``permissions`` is also ``None``.
    permissions: Replacement explicit permission ids, or ``None`` to leave
        the grant unchanged when ``scopes`` is also ``None``. Permission ids
        are unstable and may be renamed; prefer ``scopes``.
    budget_limit: A new spending limit, including fees, denominated in
        ``budget_currency``, as a decimal string. Keeps the client's existing
        reset schedule, if any. ``None`` leaves the limit unchanged.
    budget_currency: ``"sats"``, or an uppercase ISO 4217 code like ``"USD"``.
        A limit can't switch between different fiat currencies.
    budget_reset_interval: How often the limit resets, at the start of the
        next day, week, month, or year, or ``None`` to leave the reset
        schedule unchanged.
    budget_interval_count: The number of days, weeks, months, or years
        between resets. Defaults to 1.
    budget_utc_offset_mins: The timezone the resets are computed in, as a UTC
        offset in minutes. Defaults to this machine's timezone.
    clear_budget: Remove the client's spending limit and any reset schedule.
        Conflicts with every ``budget_*`` argument.
    clear_budget_reset: Stop the client's spending limit from resetting.
        Conflicts with ``budget_reset_interval``.

Returns:
    The updated :class:`ClientInfo`.

Raises:
    FfiError: If ``client_pk`` is malformed, the arguments conflict, or the
        request fails.

""")

_set_method_doc(LexeWallet, "revoke_client", """\
Permanently revoke a client, making its credentials invalid for
authentication. This cannot be undone.

Args:
    client_pk: Hex-encoded public key of the client to revoke.

Returns:
    The revoked :class:`ClientInfo`.

Raises:
    FfiError: If ``client_pk`` is malformed or the request fails.
""")

_set_method_doc(LexeWallet, "get_user_settings", """\
Get the node's :class:`UserSettings`.

Returns:
    The node's current :class:`UserSettings`.

Raises:
    FfiError: If the request fails.

Example::

    settings = wallet.get_user_settings()
    print(settings.auto_withdraw_destination)
""")

_set_method_doc(LexeWallet, "update_user_settings", """\
Update the node's :class:`UserSettings`, returning the updated settings.
Omitted settings are unchanged.

Args:
    auto_withdraw_destination: A new :class:`AutoWithdrawDestination`, or
        ``None`` to leave it unchanged. Requires the ``close_channel`` and
        ``pay_onchain`` permissions, and a client with no spending limit.
    clear_auto_withdraw_destination: Remove the auto-withdraw destination.
        Conflicts with ``auto_withdraw_destination``.
    auto_withdraw_threshold_sats: A new auto-withdraw threshold, in satoshis,
        or ``None`` to leave it unchanged. Must be at least 100,000. Requires
        the ``close_channel`` and ``pay_onchain`` permissions, and a client
        with no spending limit.
    clear_auto_withdraw_threshold: Remove the auto-withdraw threshold.
        Conflicts with ``auto_withdraw_threshold_sats``.
    preferred_fiat_currency: A new preferred fiat currency, as an uppercase
        ISO 4217 code, e.g. ``"USD"``, or ``None`` to leave it unchanged.
    auto_withdraw_paused: ``True`` to pause auto-withdrawals, ``False`` to
        resume them, or ``None`` to leave them unchanged. Resuming requires
        the ``close_channel`` and ``pay_onchain`` permissions, and a client
        with no spending limit.

Returns:
    The updated :class:`UserSettings`.

Raises:
    FfiError: If the address or currency code is malformed, the arguments
        conflict, or the request fails.

Example::

    # Withdraw everything to a fixed address once the balance exceeds
    # 1,000,000 sats.
    settings = wallet.update_user_settings(
        auto_withdraw_destination=AutoWithdrawDestination.ADDRESS(
            address="bc1q...",
        ),
        auto_withdraw_threshold_sats=1_000_000,
    )
""")

# ======================= #
# --- AsyncLexeWallet --- #
# ======================= #

AsyncLexeWallet.__doc__ = """\
Async wallet handle for interacting with a Lexe Lightning node.

For synchronous usage, use :class:`LexeWallet`.

Example::

    from lexe import AsyncLexeWallet, Credentials, RootSeed, WalletConfig

    config = WalletConfig.mainnet()
    seed = RootSeed.read(config)
    creds = Credentials.from_root_seed(seed)

    wallet = AsyncLexeWallet.load_or_fresh(config, creds)
    await wallet.signup(seed)
    await wallet.provision(creds)

    info = await wallet.node_info()
    print(f"Balance: {info.balance_sats} sats")
"""

_set_method_doc(AsyncLexeWallet, "fresh", """\
Create a fresh wallet, deleting any existing local state for this user.

Data for other users and environments is not affected.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    A new AsyncLexeWallet instance.

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(AsyncLexeWallet, "load", """\
Load an existing wallet from local state.

Raises :class:`LoadWalletError.NotFound` if no local data exists.
Use :meth:`AsyncLexeWallet.fresh` to create local state.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    The loaded AsyncLexeWallet instance.

Raises:
    LoadWalletError.NotFound: If no local data exists.
    LoadWalletError.LoadFailed: If local data is corrupted.

Example::

    try:
        wallet = AsyncLexeWallet.load(config, creds)
    except LoadWalletError.NotFound:
        wallet = AsyncLexeWallet.fresh(config, creds)
""")

_set_method_doc(AsyncLexeWallet, "load_or_fresh", """\
Load an existing wallet, or create a fresh one if none exists.
If you are authenticating with client credentials, this is generally
what you want to use.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).
    lexe_data_dir: Base data directory (default: ``~/.lexe``).

Returns:
    An AsyncLexeWallet instance (loaded or newly created).

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(AsyncLexeWallet, "without_db", """\
Create a wallet without local persistence.

Node operations (invoices, payments, node info) work normally.
Local payment cache operations (:meth:`sync_payments`,
:meth:`list_payments`, :meth:`clear_payments`) are not available and
raise if called.

Args:
    env_config: Wallet environment configuration.
    credentials: Authentication credentials (see :class:`Credentials`).

Returns:
    An AsyncLexeWallet instance without local persistence.

Raises:
    FfiError: If wallet creation fails.
""")

_set_method_doc(AsyncLexeWallet, "user_pk", """\
Get the user's hex-encoded public key.

Returns:
    The hex-encoded ed25519 user public key string.

Example::

    print(f"User PK: {wallet.user_pk}")
""")

_set_method_doc(AsyncLexeWallet, "signup", """\
Register this user with Lexe and provision their node.

Call after creating the wallet for the first time. Idempotent:
calling again for an already-signed-up user is safe.

.. important::

    After signup, persist the user's root seed!
    Without it, users lose access to their funds permanently.

Args:
    root_seed: The user's root seed.
    partner_pk: Optional hex-encoded user public key of your
        company account. Set to earn a share of fees.

Raises:
    FfiError: If signup or provisioning fails.

Example::

    await wallet.signup(seed)
    seed.write(config)  # Persist seed after signup!
""")

_set_method_doc(AsyncLexeWallet, "provision", """\
Ensures the wallet is provisioned to all recent trusted releases.

Call every time the wallet is loaded to keep the node running
the most up-to-date enclave software.

Args:
    credentials: Authentication credentials (see :class:`Credentials`).

Raises:
    FfiError: If provisioning fails.

Example::

    wallet = AsyncLexeWallet.load_or_fresh(config, creds)
    await wallet.provision(creds)
""")

_set_method_doc(AsyncLexeWallet, "node_info", """\
Get information about the node (balance, channels, version).

Returns:
    A :class:`NodeInfo` with the node's current state.

Raises:
    FfiError: If the node is unreachable.

Example::

    info = await wallet.node_info()
    print(f"Balance: {info.balance_sats} sats")
    print(f"Channels: {info.num_usable_channels}/{info.num_channels}")
""")

_set_method_doc(AsyncLexeWallet, "analyze", """\
Analyze a Bitcoin or Lightning payment string.

Returns the routes found (as ``AnalyzeResponse``). ``payables`` holds outbound
payment routes, sorted from most to least recommended; each ``PayableDetails``
includes the payable string, parsed :class:`PaymentMethod`, amount constraints,
description, and expiration. ``claimables`` holds inbound claim routes (e.g.
LNURL-withdraw); each :class:`ClaimableDetails` includes the claimable string,
parsed :class:`ClaimMethod`, description, and amount constraints.

Supported encodings:

- BIP 321 URI: ``bitcoin:bc1...``
- Lightning URI: ``lightning:ln...``
- BOLT 11 invoice: ``lnbc1...``
- BOLT 12 offer: ``lno1...``
- Onchain bitcoin address: ``bc1...``
- Human Bitcoin Address: ``₿username@lexe.app``
- Lightning Address: ``username@lexe.app``
- LNURL: ``lnurl1...`` or ``lnurlp://domain.com/path``
- Lexe link: ``https://lexe.app/pay?to=...`` or ``lexe:...``

Within the encodings, the following payment methods are supported:

- BOLT 11 invoice
- BOLT 12 offer
- Bitcoin address
- Lightning Address
- LNURL-pay

And the following claim methods are supported:

- LNURL-withdraw

Args:
    payable: The string-encoded payment method.

Returns:
    An :class:`AnalyzeResponse` with ``payables`` (outbound payment routes,
    sorted from most to least recommended) and ``claimables`` (inbound claim
    routes, e.g. LNURL-withdraw).

Raises:
    FfiError: If no valid payment methods were found.

Example::

    resp = await wallet.analyze("username@lexe.app")
    details = resp.payables[0]
    print(details.payable)         # "https://lexe.app/.well-known/lnurlp/satoshi"
    print(details.method)          # PaymentMethod.LNURL_PAY(...)
    print(details.min_amount_sats) # minimum payable amount
    print(details.max_amount_sats) # maximum payable amount
""")

_set_method_doc(AsyncLexeWallet, "pay", """\
Pay any string which encodes a Bitcoin or Lightning payment method.

If there are multiple encoded payment methods, the best recommended one is
chosen. For finer control, use :meth:`analyze` first, then call the
specific pay method (:meth:`pay_invoice`, :meth:`pay_offer`, etc.).

Supported encodings:

- BIP 321 URI: ``bitcoin:bc1...``
- Lightning URI: ``lightning:ln...``
- BOLT 11 invoice: ``lnbc1...``
- BOLT 12 offer: ``lno1...``
- Onchain bitcoin address: ``bc1...``
- Human Bitcoin Address: ``₿username@lexe.app``
- Lightning Address: ``username@lexe.app``
- LNURL: ``lnurl1...`` or ``lnurlp://domain.com/path``
- Lexe link: ``https://lexe.app/pay?to=...`` or ``lexe:...``

Args:
    payable: The string to pay.
    amount_sats: Amount in satoshis to pay. Required if the payable has no
        encoded amount. If both the payable and ``amount_sats`` specify an
        amount, they must match. For LNURL payables, the amount must fall
        within the receiver's minimum and maximum range.
    message: Optional message to the recipient (BOLT12 offers, LNURL).
    personal_note: Optional personal note (not visible to recipient).
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, Lightning payments limit routing fees to
        100 sats + 1% of the amount, and on-chain payments have no limit.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal state
    (completed or failed). Exception: onchain sends return immediately with the
    payment still in a pending state, since on-chain confirmation takes ~1 hour.

Raises:
    FfiError: If the payable string is invalid, the amount is missing or
        out of range, or payment initiation fails.

Example::

    payment = await wallet.pay("username@lexe.app", amount_sats=1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(AsyncLexeWallet, "create_invoice", """\
Create a BOLT 11 Lightning invoice.

Args:
    expiration_secs: Invoice expiration duration in seconds (e.g. ``3600``
        for 1 hour), or ``None`` for a default of ``86400`` (1 day).
        Max: ``604800`` (1 week).
    amount_sats: Amount in satoshis, or ``None`` for an amountless invoice.
    description: Optional description shown to the payer.
    description_hash: Hex-encoded SHA-256 hash (64 chars) to encode as the
        invoice's description hash, as required by e.g. LNURL-pay (LUD-06),
        Nostr zaps (NIP-57), and x402.
        Mutually exclusive with ``description``.
    personal_note: Optional personal note (not visible to the payer).
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm).
        Must be set if ``partner_pk`` is set.
    partner_base_fee_sats: Partner base fee in satoshis. If set,
        ``amount_sats`` must also be set.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The payer will not see it. If
        provided, it must be at most 4096 bytes.

Returns:
    A :class:`CreateInvoiceResponse` with the invoice string and metadata.

Raises:
    FfiError: If the node is offline or the request fails.

Example::

    resp = await wallet.create_invoice(3600, 1000, "Coffee")
    print(resp.invoice)      # BOLT 11 invoice string
    print(resp.amount_sats)  # 1000
""")

_set_method_doc(AsyncLexeWallet, "pay_invoice", """\
Pay a BOLT 11 Lightning invoice.

Idempotency: retries with the same invoice payment hash will return
the existing payment, even if it failed.

Args:
    invoice: BOLT 11 invoice string to pay.
    fallback_amount_sats: Required if the invoice has no amount encoded.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm),
        paid on top of the routing fees.
    partner_base_fee_sats: Partner base fee in satoshis, paid on top of the
        routing fees.
    lud12_comment: A LUD-12 comment the caller already sent when requesting
        this invoice over LNURL-pay. Stored with the payment as its
        ``message``; nothing is sent to the recipient. If provided, it must
        be non-empty and <= 200 chars / 512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the invoice is invalid or payment initiation fails.

Example::

    payment = await wallet.pay_invoice(bolt11_string)
    print(f"Payment {payment.status}")
""")

_set_method_doc(AsyncLexeWallet, "create_offer", """\
Create a BOLT 12 offer to receive Lightning payments.

Unlike invoices, offers are reusable: multiple payments can be made to
it, including from multiple payers.

Args:
    description: Optional description shown to the sender when they scan
        the offer. If provided, it must be non-empty and no longer than
        200 chars / 512 UTF-8 bytes.
    min_amount_sats: Optional minimum payment amount in satoshis.
    expiration_secs: Optional expiration time in seconds from now.

Returns:
    A :class:`CreateOfferResponse` with the BOLT 12 offer string.

Raises:
    FfiError: If the node is offline or the request fails.

Example::

    resp = await wallet.create_offer(description="Donations")
    print(resp.offer)  # BOLT 12 offer string
""")

_set_method_doc(AsyncLexeWallet, "pay_offer", """\
Pay a BOLT 12 offer over Lightning.

Idempotency: retries with the same ``client_payment_id`` will return the
existing payment, even if it failed.

Args:
    offer: BOLT 12 offer string to pay.
    amount_sats: Amount to pay in satoshis.
    message: Optional message visible to the receiver.
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    client_payment_id: An optional client-generated ID that also serves as an
        idempotency key (see :class:`ClientPaymentId`).
        Use a fresh ID for each new payment. Reuse the same ID for retries.
        If ``None``, each ``pay_offer`` will generate a random ID. Separate
        calls will not be idempotent.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the offer is invalid or payment initiation fails.

Example::

    client_payment_id = ClientPaymentId.generate()
    payment = await wallet.pay_offer(
        bolt12_offer, 1000, client_payment_id=client_payment_id,
    )
    print(f"Payment {payment.status}")
""")

_set_method_doc(AsyncLexeWallet, "get_next_unused_address", """\
Get an unused Bitcoin address which can be used to receive on-chain funds.

Returns an address with no payments to it as of the node's latest sync.
Repeated calls return the same address until a payment is detected, so the
address may have been previously issued to a different caller. Sending to it
thus carries a small chance of address reuse.

The upside, however, is that the node can afford to sync and check for
payments to this address indefinitely. This method is thus suitable for
peer-to-peer payments or as a possibly-reused deposit address.

Returns:
    A :class:`GetNextUnusedAddressResponse` with the Bitcoin address.

Example::

    resp = await wallet.get_next_unused_address()
    print(f"Deposit address: {resp.address}")
""")

_set_method_doc(AsyncLexeWallet, "get_exclusive_address", """\
Get an exclusive Bitcoin address which can be used to receive on-chain funds.

Every call returns a new address which has never been issued before, to this or
any other client of this wallet, and never will be again. A payment to it can
thus be attributed to exactly one caller, which suits per-invoice receives, e.g.
a payment gateway issuing one address per invoice, or a service giving each
customer their own deposit address.

The node does not watch exclusive addresses for incoming payments. Funds sent to
one are detected only when you call ``check_address``, so poll it for as long as
you still expect a payment.

If you only want to avoid address reuse, or to receive a one-off payment, use
``get_next_unused_address`` instead. It rotates after each payment, and the node
watches it indefinitely.

Returns:
    A :class:`GetExclusiveAddressResponse` with the Bitcoin address.

Example::

    resp = await wallet.get_exclusive_address()
    print(f"Invoice address: {resp.address}")
""")

_set_method_doc(AsyncLexeWallet, "check_address", """\
Check an address from ``get_exclusive_address`` for new payments, which the
node does not otherwise detect. Records any payments to the address, then
returns those that are unconfirmed, or confirmed at or after the previous
check's block height (on the first check, all of them). A payment can thus be
returned more than once.

Args:
    address: The address to check.

Returns:
    A :class:`CheckAddressResponse` with the payments received at the address.

Example::

    resp = await wallet.check_address(address)
    for p in resp.payments:
        print(f"Payment received: {p.index}")
""")

_set_method_doc(AsyncLexeWallet, "pay_onchain", """\
Send Bitcoin on-chain to the given address.

Idempotency: retries with the same ``client_payment_id`` will return the
existing payment, even if it failed.

Args:
    address: Bitcoin address to send to.
    amount_sats: Amount to send in satoshis.
    priority: Optional :class:`ConfirmationPriority` controlling how quickly
        the transaction should confirm. A higher priority pays a higher
        on-chain fee. Defaults to ``NORMAL``.
    client_payment_id: An optional client-generated ID that also serves as an
        idempotency key (see :class:`ClientPaymentId`).
        Use a fresh ID for each new payment. Reuse the same ID for retries.
        If ``None``, each ``pay_onchain`` will generate a random ID. Separate
        calls will not be idempotent.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in on-chain fees. The send
        fails if the fee at the chosen ``priority`` exceeds this limit. If
        ``None``, there is no limit.

Returns:
    The resulting :class:`Payment`, returned without waiting for confirmations.
    On-chain sends finalize after 6 confirmations (~1 hour); use
    :meth:`wait_for_payment` to await it.

Raises:
    FfiError: If the address is invalid or payment initiation fails.

Example::

    client_payment_id = ClientPaymentId.generate()
    payment = await wallet.pay_onchain(
        "bc1q...", 10_000, client_payment_id=client_payment_id,
    )
    print(f"Broadcast {payment.txid}")
""")

_set_method_doc(AsyncLexeWallet, "pay_onchain_preflight", """\
Preflight an on-chain send: validate the address and amount and estimate the
fee at every priority, without sending.

Send via :meth:`pay_onchain` with the chosen priority.

Args:
    address: Bitcoin address to send to.
    amount_sats: Amount to send in satoshis.
    client_payment_id: The :class:`ClientPaymentId` the send will use, if
        known. A preflight for an ID that was already sent is rejected.
    fee_limit_sats: The fee limit the send will use, if any. The preflight
        fails if the normal or background fee exceeds it.

Returns:
    A :class:`PayOnchainPreflightResponse` with the fee at each priority.

Raises:
    FfiError: If the address or amount is invalid, or fee estimation fails.

Example::

    resp = await wallet.pay_onchain_preflight("bc1q...", 10_000)
    print(f"Normal fee: {resp.normal_fees_sats} sats")
""")

_set_method_doc(AsyncLexeWallet, "pay_lnurl", """\
Pay an LNURL via the ``payRequest`` flow.

Use :meth:`analyze` to get the associated :class:`LnurlPayRequest`, which
contains information on amount constraints, message length limits, and more.

``pay_lnurl`` is not currently idempotent. Each call will fetch and pay a
different invoice.

Args:
    lnurl: LNURL string to pay to.
    amount_sats: Amount to pay in satoshis. If the LNURL endpoint specifies a
        minimum or maximum amount, this value must satisfy those limits.
    message: Optional message visible to the recipient. It is only sent if the
        LNURL endpoint supports it, and is truncated to the endpoint's length
        limit if needed.
    personal_note: Optional personal note (not visible to the receiver).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    partner_pk: Hex-encoded user_pk of a Lexe partner setting custom fees.
        Must be set for partner fee fields to take effect. The total partner
        fee must be at least 0.5% (5000 ppm) and less than 50% (500,000 ppm)
        of the payment amount.
    partner_prop_fee_ppm: Partner proportional fee in parts per million (ppm),
        paid on top of the routing fees.
    partner_base_fee_sats: Partner base fee in satoshis, paid on top of the
        routing fees.
    metadata: Optional opaque JSON text to store with this payment, returned
        as-is in ``Payment.metadata``. The receiver will not see it. If
        provided, it must be at most 4096 bytes.
    fee_limit_sats: The most this payment may pay in total fees, as reported
        in ``Payment.fees_sats``. The payment fails if it can't be sent within
        this limit. If ``None``, routing fees are limited to 100 sats + 1% of
        the amount.

Returns:
    The resulting :class:`Payment`, returned once it reaches a terminal
    state (completed or failed).

Raises:
    FfiError: If the LNURL is invalid or payment initiation fails.

Example::

    payment = await wallet.pay_lnurl(lnurl_string, 1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(AsyncLexeWallet, "withdraw_lnurl", """\
Withdraw an LNURL via the ``withdrawRequest`` flow.

Use :meth:`analyze` to get the associated :class:`LnurlWithdrawRequest`, which
contains information on amount constraints, default description, and more.

Args:
    lnurl: LNURL string to withdraw from.
    amount_sats: Optional amount to withdraw in satoshis. Must satisfy the
        minimum and maximum limits set by the LNURL endpoint. If ``None``, the
        maximum amount is withdrawn.
    description: Optional description encoded into the withdrawal invoice and
        visible to the LNURL endpoint. If ``None``, the description specified by
        the LNURL endpoint (if any) is used.
    personal_note: Optional private note (not visible to the LNURL endpoint).
        If provided, it must be non-empty and no longer than 200 chars /
        512 UTF-8 bytes.
    metadata: Optional opaque JSON text to store with this withdrawal, returned
        as-is in ``Payment.metadata``. The LNURL endpoint will not see it. If
        provided, it must be at most 4096 bytes.

Returns:
    The resulting :class:`Payment`, returned once the withdrawal reaches a
    terminal state (completed or failed).

Raises:
    FfiError: If the LNURL is invalid or initiating the withdrawal fails.

Example::

    payment = await wallet.withdraw_lnurl(lnurl_string, 1000)
    print(f"Payment {payment.status}")
""")

_set_method_doc(AsyncLexeWallet, "buy_with_cash_app", """\
Buy Bitcoin with Cash App.

Given an amount of Bitcoin that the user wants to buy, returns a Cash App URL
that you can redirect your user to complete the purchase. Cash App buys are
instant and land directly into Lexe wallet.

Args:
    amount_sats: Amount of Bitcoin to buy in satoshis. Must be at least 5000.

Returns:
    A :class:`CashAppBuyResponse` whose ``redirect_url`` you should send your
    user to, to complete the purchase. For the smoothest experience, encourage
    them to open it on a device where Cash App is already set up.

Raises:
    FfiError: If the amount is below the minimum or the request fails.

Example::

    resp = await wallet.buy_with_cash_app(5000)
    print(resp.redirect_url)  # Redirect your user here
""")

_set_method_doc(AsyncLexeWallet, "get_human_bitcoin_address", """\
Get the user's Human Bitcoin Address.

The Human Bitcoin Address (BIP 353), e.g. ``₿username@lexe.app``, is a
human-readable address which others can pay to send Bitcoin to this wallet.
It also works as a Lightning Address (``username@lexe.app``) for senders which
support LNURL but not BIP 353.

Returns:
    A :class:`GetHumanBitcoinAddressResponse` with the Human Bitcoin Address,
    the Lightning Address, the BOLT 12 offer that the address resolves to,
    and whether the username can currently be changed.

Raises:
    FfiError: If the request fails.

Example::

    resp = await wallet.get_human_bitcoin_address()
    print(resp.human_bitcoin_address)
""")

_set_method_doc(AsyncLexeWallet, "update_human_bitcoin_address", """\
Claim or update the user's custom Human Bitcoin Address.

Sets this wallet's Human Bitcoin Address to ``₿{username}@lexe.app`` and its
Lightning Address to ``{username}@lexe.app``. Usernames must be 6 to 24
characters of lowercase alphanumerics and hyphens, and must not start with,
end with, or contain consecutive hyphens.

Claiming requires a total wallet balance of at least 10000 sats. Once claimed,
the username can be changed for 24 hours, then is frozen for 90 days.

Args:
    username: The username to claim, e.g. ``"username"`` for
        ``₿username@lexe.app``.

Returns:
    A :class:`GetHumanBitcoinAddressResponse` with the new Human Bitcoin
    Address, the Lightning Address, the BOLT 12 offer that the address
    resolves to, and whether the username can currently be changed.

Raises:
    FfiError: If the username is invalid or taken, the wallet balance is
        below the minimum, or the username is frozen.

Example::

    resp = await wallet.update_human_bitcoin_address("username")
    print(resp.human_bitcoin_address)
""")

_set_method_doc(AsyncLexeWallet, "create_payer_proof", """\
Create a proof that you paid a BOLT 12 offer.

The returned proof (``lnp1...``) proves to any third party that the offer's
invoice was paid. A proof always carries the payer id, payment hash, payee
node id, signature, and invoice features (if present); ``disclosures`` names
which of the invoice's remaining fields to reveal on top of those.

Args:
    index: The index of the payment to prove. Must be a completed outbound
        offer payment.
    disclosures: A :class:`PayerProofDisclosures` naming which of the paid
        invoice's optional fields to disclose. By default, discloses
        ``offer_description``, ``invreq_payer_note``, ``invoice_amount``, and
        ``invoice_created_at``.
    proof_note: An optional note bound to the proof, readable by anyone the
        proof is shown to. If provided, must be non-empty and no longer than
        200 chars / 512 UTF-8 bytes.

Returns:
    A :class:`CreatePayerProofResponse` with the bech32-encoded proof.

Raises:
    FfiError: If the payment is not a completed outbound offer payment, the
        proof note is invalid, or a requested TLV type cannot be disclosed.

Example::

    resp = await wallet.create_payer_proof(
        payment.index,
        disclosures=PayerProofDisclosures(invoice_amount=True),
        proof_note="3f9a2c8e1b7d40561a0e",
    )
    print(resp.proof)
""")

_set_method_doc(AsyncLexeWallet, "sync_payments", """\
Sync payments from the user node to the local payments cache.

Call periodically to keep local payment data up to date.

Returns:
    A :class:`PaymentSyncSummary`. Callers can use this to determine if there
    are new/updated payments after the sync.

Raises:
    FfiError: If the node is unreachable.

Example::

    summary = await wallet.sync_payments()
    print(f"New: {summary.num_new}, Updated: {summary.num_updated}")
    print(f"Latest payment updated index: {summary.latest_updated_index}")
""")

_set_method_doc(AsyncLexeWallet, "list_payments", """\
List payments from local storage with cursor-based pagination.

Reads from the local database only (no network calls).
Use :meth:`sync_payments` to fetch the latest data from the node
if needed.

Args:
    filter: Which payments to include:
        :attr:`PaymentFilter.ALL`,
        :attr:`PaymentFilter.PENDING`,
        :attr:`PaymentFilter.COMPLETED`,
        :attr:`PaymentFilter.FAILED`, or
        :attr:`PaymentFilter.FINALIZED` (completed or failed).
    order: Sort order (:attr:`Order.DESC` or :attr:`Order.ASC`).
        Defaults to ``DESC`` (newest first).
    limit: Maximum number of payments to return. Defaults to ``100``.
    after: Pagination cursor. Pass ``next_index`` from a previous
        response to get the next page. Defaults to ``None`` (first page).

Returns:
    A :class:`ListPaymentsResponse` with payments and a ``next_index``
    cursor for fetching the next page (``None`` if no more results).

Raises:
    FfiError: If ``after`` is not a valid payment index string.

Example::

    await wallet.sync_payments()

    # First page
    resp = wallet.list_payments(PaymentFilter.ALL)
    for p in resp.payments:
        print(f"{p.index}: {p.amount_sats} sats ({p.status})")

    # Next page
    if resp.next_index is not None:
        resp = wallet.list_payments(PaymentFilter.ALL, after=resp.next_index)
""")

_set_method_doc(AsyncLexeWallet, "clear_payments", """\
Clear all locally cached payment data for this wallet.

Clears the local payment cache only. Remote data on the node is
not affected. Call :meth:`sync_payments` to re-populate.

Raises:
    FfiError: If the local database cannot be cleared.
""")

_set_method_doc(AsyncLexeWallet, "wait_for_payment", """\
Wait for a payment to reach a terminal state (completed or failed)
and return the payment information.

Blocks until the payment finalizes or the timeout is reached.
A ``None`` timeout waits indefinitely.

Args:
    index: Payment index string.
    timeout_secs: Maximum wait time in seconds. Waits indefinitely if
        omitted.

Returns:
    The finalized :class:`Payment`.

Raises:
    FfiError: If the timeout is exceeded or the node is unreachable.

Example::

    resp = await wallet.create_invoice(amount_sats=1000)
    # Wait until someone pays the invoice (or it expires / fails).
    payment = await wallet.wait_for_payment(resp.index)
    assert payment.status in (PaymentStatus.COMPLETED, PaymentStatus.FAILED)
""")

_set_method_doc(AsyncLexeWallet, "wait_for_next_payment", """\
Wait until a payment is updated later than ``start_index``, then return it.

Useful for tailing payment updates one-by-one.

Handling should be idempotent: the same payment is returned again each time
it is updated. If your handling of an update fails, resuming from the same
``start_index`` will eventually yield that payment again.

Args:
    start_index: Only return a payment updated later than this index. Pass
        the previous response's ``next_start_index`` to keep tailing. If
        ``None``, waits for the next update unseen by either the wallet DB
        (if persistence enabled) or the user node (if persistence disabled).
    timeout_secs: Maximum wait time in seconds. Waits indefinitely if
        omitted.

Returns:
    A :class:`WaitForNextPaymentResponse` holding the updated ``payment``
    and the ``next_start_index`` to resume from.

Raises:
    FfiError: If the timeout is exceeded or the node is unreachable.

Example::

    # Tail payment updates as they arrive.
    start_index = None
    while True:
        resp = await wallet.wait_for_next_payment(start_index=start_index)
        handle(resp.payment)
        start_index = resp.next_start_index
""")

_set_method_doc(AsyncLexeWallet, "get_payment", """\
Get a specific payment by its index.

Args:
    index: Payment index string
        (format: ``<created_at_ms>-<payment_id>``).

Returns:
    The :class:`Payment`, or ``None`` if not found locally.

Raises:
    FfiError: If the index is malformed or the request fails.
""")

_set_method_doc(AsyncLexeWallet, "get_payment_by_id", """\
Get a specific payment by its id.

Args:
    id: The part of the payment's ``index`` (or updated index) after the
        ``-``, e.g. ``ln_<payment_hash>`` for a BOLT 11 invoice payment or
        ``fs_<client_payment_id>`` for a BOLT 12 offer send.

Returns:
    The :class:`Payment`, or ``None`` if not found locally.

Raises:
    FfiError: If the id is malformed or the request fails.
""")

_set_method_doc(AsyncLexeWallet, "get_updated_payments", """\
Get a batch of payments in ascending ``updated_at`` order, starting from
a given ``updated_at`` index.

Useful for tailing / syncing payment updates as they occur. Fetches directly
from the user node (does not read from or write to the local payments cache).

Args:
    start_index: The cursor at which the results should start, exclusive.
        If ``None``, starts from the oldest-updated payment, inclusive.
    limit: Maximum number of payments to return. If ``None``, there is no
        limit, though wallets without persistence are capped at 100.

Returns:
    A :class:`GetUpdatedPaymentsResponse` with the updated payments and
    an ``updated_index`` cursor for fetching the next page.

Raises:
    FfiError: If ``start_index`` is malformed or the request fails.

Example::

    resp = await wallet.get_updated_payments()
    for p in resp.payments:
        print(f"{p.index}: {p.status}")

    # Next page
    if resp.updated_index is not None:
        resp = await wallet.get_updated_payments(start_index=resp.updated_index)
""")

_set_method_doc(AsyncLexeWallet, "update_personal_note", """\
Update a payment's personal note.

Call :meth:`sync_payments` first so the payment exists locally.

Args:
    index: Payment index string.
    personal_note: New personal note text, or ``None`` to clear.
        If provided, it must be non-empty and <= 200 chars / 512 UTF-8 bytes.

Raises:
    FfiError: If the payment doesn't exist locally.
""")

_set_method_doc(AsyncLexeWallet, "cancel_payment", """\
Cancel an inbound invoice payment. Idempotent.

Args:
    index: Payment index string.

Raises:
    FfiError: If the payment doesn't exist or cannot be canceled.

Example::

    await wallet.cancel_payment(payment_index)
""")

_set_method_doc(AsyncLexeWallet, "list_channels", """\
List this node's Lightning channels.

All of this node's Lightning channels are connected to the Lexe LSP.

Returns:
    A list of :class:`ChannelDetails`.

Raises:
    FfiError: If the node is unreachable.

Example::

    for channel in await wallet.list_channels():
        print(f"{channel.channel_id}: {channel.our_balance_sats} sats")
""")

_set_method_doc(AsyncLexeWallet, "open_channel", """\
Open a Lightning channel from this node to Lexe's LSP.

Args:
    value_sats: The value of the channel to open, in satoshis.
    user_channel_id: An optional idempotency key, serialized as a 32-character
        hex string (16 bytes). Retrying with the same id won't open a duplicate
        channel. A random id is generated if omitted.

Returns:
    An :class:`OpenChannelResponse` with the ids of the newly opened channel.

Raises:
    FfiError: If the channel could not be opened.

Example::

    resp = await wallet.open_channel(value_sats=100_000)
    print(f"Opened channel: {resp.channel_id}")
""")

_set_method_doc(AsyncLexeWallet, "close_channel", """\
Close a Lightning channel.

Args:
    channel_id: The id of the channel to close, serialized as a 64-character hex
        string (32 bytes).

Raises:
    FfiError: If the channel could not be closed.

Example::

    await wallet.close_channel(channel_id)
""")

_set_method_doc(AsyncLexeWallet, "client_info", """\
Get info about the credentials associated with this :class:`AsyncLexeWallet`.

Includes granted scopes and permissions, expiration, etc.

Returns:
    A :class:`GetClientInfoResponse` describing this wallet's credentials.

Raises:
    FfiError: If the request fails.

Example::

    info = await wallet.client_info()
    print(f"{info.kind}: {info.scopes}")
""")

_set_method_doc(AsyncLexeWallet, "list_clients", """\
List the clients authorized to control this node.

Revoked and expired clients are not included.

Returns:
    A dict mapping each client's hex-encoded public key to its
    :class:`ClientInfo`.

Raises:
    FfiError: If the request fails.

Example::

    for pk, client in (await wallet.list_clients()).items():
        print(f"{pk}: {client.label}")
""")

_set_method_doc(AsyncLexeWallet, "create_client", """\
Create a new client authorized to control this node.

The returned credentials grant the access selected via ``scopes`` and
``permissions`` without exposing the root seed, and can be revoked at any time
with :meth:`revoke_client`.

Args:
    scopes: Permission scopes to grant (e.g. ``[Scope.READ]``). At least one
        scope or explicit permission is required.
    expires_at_ms: The client's expiration (ms since UNIX epoch), or
        ``None`` for a client that never expires. Use carefully!
    label: An optional label of at most 64 UTF-8 bytes.
    permissions: Optional explicit permission ids beyond ``scopes``.
        Permission ids are unstable and may be renamed; prefer ``scopes``.
    budget_limit: The client's spending limit, including fees, denominated
        in ``budget_currency``, as a decimal string. ``None`` means no
        spending limit.
    budget_currency: ``"sats"``, or an uppercase ISO 4217 code like ``"USD"``.
    budget_reset_interval: How often the limit resets, at the start of the
        next day, week, month, or year. ``None`` applies the limit to the
        client's total spending.
    budget_interval_count: The number of days, weeks, months, or years
        between resets. Defaults to 1.
    budget_utc_offset_mins: The timezone the resets are computed in, as a UTC
        offset in minutes. Defaults to this machine's timezone.

Returns:
    A :class:`CreateClientResponse` with the new client's public key and
    credentials.

Raises:
    FfiError: If the budget arguments are invalid or the request fails.

Example::

    # Pass expires_at_ms=None to opt into a never-expiring client.
    resp = await wallet.create_client([Scope.FULL], expires_at_ms=None, label="my-server")
    # Store the credentials somewhere safe; reload later with
    # ClientCredentials.from_string(...).
    creds_str = resp.client_credentials.export_string()

    # A spending client limited to 20 USD per month. The limit first resets
    # at the start of next month, in this machine's timezone.
    resp = await wallet.create_client(
        [Scope.SPEND],
        expires_at_ms=None,
        budget_limit="20",
        budget_currency="USD",
        budget_reset_interval=BudgetResetInterval.MONTHLY,
    )

""")

_set_method_doc(AsyncLexeWallet, "update_client", """\
Update a client's label, expiration, scopes, permissions, or budget.

If either ``scopes`` or ``permissions`` is provided, together they replace
the client's complete grant; an omitted set is treated as empty. The resulting
grant must contain at least one scope or permission.

Args:
    client_pk: Hex-encoded public key of the client to update.
    label: A new label, or ``None`` to leave it unchanged.
    clear_label: Remove the client's label. Conflicts with ``label``.
    expires_at_ms: A new expiration (ms since UNIX epoch), or ``None`` to
        leave it unchanged.
    clear_expiration: Clear the client's expiration, so it never expires.
        Use carefully! Conflicts with ``expires_at_ms``.
    scopes: Replacement permission scopes, or ``None`` to leave the grant
        unchanged when ``permissions`` is also ``None``.
    permissions: Replacement explicit permission ids, or ``None`` to leave
        the grant unchanged when ``scopes`` is also ``None``. Permission ids
        are unstable and may be renamed; prefer ``scopes``.
    budget_limit: A new spending limit, including fees, denominated in
        ``budget_currency``, as a decimal string. Keeps the client's existing
        reset schedule, if any. ``None`` leaves the limit unchanged.
    budget_currency: ``"sats"``, or an uppercase ISO 4217 code like ``"USD"``.
        A limit can't switch between different fiat currencies.
    budget_reset_interval: How often the limit resets, at the start of the
        next day, week, month, or year, or ``None`` to leave the reset
        schedule unchanged.
    budget_interval_count: The number of days, weeks, months, or years
        between resets. Defaults to 1.
    budget_utc_offset_mins: The timezone the resets are computed in, as a UTC
        offset in minutes. Defaults to this machine's timezone.
    clear_budget: Remove the client's spending limit and any reset schedule.
        Conflicts with every ``budget_*`` argument.
    clear_budget_reset: Stop the client's spending limit from resetting.
        Conflicts with ``budget_reset_interval``.

Returns:
    The updated :class:`ClientInfo`.

Raises:
    FfiError: If ``client_pk`` is malformed, the arguments conflict, or the
        request fails.

""")

_set_method_doc(AsyncLexeWallet, "revoke_client", """\
Permanently revoke a client, making its credentials invalid for
authentication. This cannot be undone.

Args:
    client_pk: Hex-encoded public key of the client to revoke.

Returns:
    The revoked :class:`ClientInfo`.

Raises:
    FfiError: If ``client_pk`` is malformed or the request fails.
""")

_set_method_doc(AsyncLexeWallet, "get_user_settings", """\
Get the node's :class:`UserSettings`.

Returns:
    The node's current :class:`UserSettings`.

Raises:
    FfiError: If the request fails.

Example::

    settings = await wallet.get_user_settings()
    print(settings.auto_withdraw_destination)
""")

_set_method_doc(AsyncLexeWallet, "update_user_settings", """\
Update the node's :class:`UserSettings`, returning the updated settings.
Omitted settings are unchanged.

Args:
    auto_withdraw_destination: A new :class:`AutoWithdrawDestination`, or
        ``None`` to leave it unchanged. Requires the ``close_channel`` and
        ``pay_onchain`` permissions, and a client with no spending limit.
    clear_auto_withdraw_destination: Remove the auto-withdraw destination.
        Conflicts with ``auto_withdraw_destination``.
    auto_withdraw_threshold_sats: A new auto-withdraw threshold, in satoshis,
        or ``None`` to leave it unchanged. Must be at least 100,000. Requires
        the ``close_channel`` and ``pay_onchain`` permissions, and a client
        with no spending limit.
    clear_auto_withdraw_threshold: Remove the auto-withdraw threshold.
        Conflicts with ``auto_withdraw_threshold_sats``.
    preferred_fiat_currency: A new preferred fiat currency, as an uppercase
        ISO 4217 code, e.g. ``"USD"``, or ``None`` to leave it unchanged.
    auto_withdraw_paused: ``True`` to pause auto-withdrawals, ``False`` to
        resume them, or ``None`` to leave them unchanged. Resuming requires
        the ``close_channel`` and ``pay_onchain`` permissions, and a client
        with no spending limit.

Returns:
    The updated :class:`UserSettings`.

Raises:
    FfiError: If the address or currency code is malformed, the arguments
        conflict, or the request fails.

Example::

    # Withdraw everything to a fixed address once the balance exceeds
    # 1,000,000 sats.
    settings = await wallet.update_user_settings(
        auto_withdraw_destination=AutoWithdrawDestination.ADDRESS(
            address="bc1q...",
        ),
        auto_withdraw_threshold_sats=1_000_000,
    )
""")

# ================ #
# --- Payments --- #
# ================ #

lexe.ConfirmationPriority.__doc__ = """\
Confirmation priority for on-chain Bitcoin transactions.

- **HIGH** -- Fastest confirmation (highest fees).
- **NORMAL** -- Standard confirmation target.
- **BACKGROUND** -- Lowest fees (slowest confirmation).
"""

lexe.PaymentDirection.__doc__ = """\
Direction of a payment relative to this wallet.

- **INBOUND** -- Incoming payment (receiving funds).
- **OUTBOUND** -- Outgoing payment (sending funds).
- **INFO** -- Informational (e.g. channel open/close events).
"""

lexe.PaymentRail.__doc__ = """\
Technical rail used to fulfill a payment.

- **ONCHAIN** -- On-chain Bitcoin transaction.
- **INVOICE** -- Lightning BOLT 11 invoice.
- **OFFER** -- Lightning BOLT 12 offer.
- **SPONTANEOUS** -- Spontaneous (keysend) Lightning payment.
- **WAIVED_FEE** -- Internal waived fee.
- **UNKNOWN** -- Unknown rail from a newer node version.
"""

lexe.PaymentStatus.__doc__ = """\
Status of a payment.

- **PENDING** -- Payment is in progress.
- **COMPLETED** -- Payment completed successfully.
- **FAILED** -- Payment failed.
"""

lexe.PaymentFilter.__doc__ = """\
Filter for listing payments.

- **ALL** -- Include all payments.
- **PENDING** -- Only pending payments.
- **COMPLETED** -- Only completed payments.
- **FAILED** -- Only failed payments.
- **FINALIZED** -- Only finalized payments (completed or failed).
"""

lexe.Order.__doc__ = """\
Sort order for listing results.

- **ASC** -- Ascending order (oldest first).
- **DESC** -- Descending order (newest first).
"""

lexe.PaymentKind.__doc__ = """\
Application-level kind for a payment.

- **ONCHAIN** -- On-chain Bitcoin payment.
- **INVOICE** -- Lightning BOLT 11 invoice payment.
- **OFFER** -- Lightning BOLT 12 offer payment.
- **SPONTANEOUS** -- Spontaneous (keysend) Lightning payment.
- **WAIVED_CHANNEL_FEE** -- Waived channel fee.
- **WAIVED_LIQUIDITY_FEE** -- Waived liquidity fee.
- **BUY_CASH_APP** -- A buy funded via Cash App.
- **LIGHTNING_ADDRESS** -- A payment to or from a Lightning Address.
- **HUMAN_BITCOIN_ADDRESS** -- A payment to or from a BIP353 Human Bitcoin
  Address.
- **PARTNER_FEE_PAYOUT** -- Revenue share paid out to a partner for the
  partner fees they charged.
- **AUTO_WITHDRAW_ONCHAIN** -- An auto-withdrawal sent as an on-chain sweep.
- **EXCLUSIVE_ADDRESS** -- An on-chain receive to an exclusive address.
- **UNKNOWN** -- Unknown kind from a newer node version.
"""

lexe.Invoice.__doc__ = """\
A BOLT 11 Lightning invoice.

Attributes:
    string: Full bech32-encoded invoice string.
    description: Invoice description, if present.
    description_hash: Hex-encoded description hash, if present.
    created_at_ms: Creation timestamp (ms since UNIX epoch).
    expires_at_ms: Expiration timestamp (ms since UNIX epoch).
    amount_sats: Amount in satoshis, if specified.
    payee_pubkey: Hex-encoded payee node public key.
"""

lexe.Offer.__doc__ = """\
A BOLT 12 Lightning offer.

Attributes:
    string: Full BOLT 12 offer string.
    description: Offer description, if present.
    expires_at_ms: Offer expiration time (ms since UNIX epoch), if any.
    min_amount_sats: Minimum payable amount, in satoshis.
    payee: Self-reported payee name.
    payee_pubkey: Hex-encoded payee node public key.
"""

lexe.LnurlPayRequest.__doc__ = """\
The validated and parsed LNURL-pay request ("payRequest").

Attributes:
    callback: Callback URL to request invoice from.
    min_sendable_sats: Minimum sendable amount, in satoshis.
    max_sendable_sats: Maximum sendable amount, in satoshis.
    metadata: Parsed :class:`LnurlPayRequestMetadata` with description and
        description hash.
    comment_allowed: LUD-12 max comment length in characters, if comments
        are supported. ``None`` if comments are not supported.
"""

lexe.LnurlPayRequestMetadata.__doc__ = """\
The metadata inside a :class:`LnurlPayRequest`.

Attributes:
    description: Short description from ``text/plain`` (required, LUD-06).
    long_description: Long description from ``text/long-desc`` (optional,
        LUD-06). Can be displayed to the user when prompting the user for
        an amount.
    image_png_base64: PNG thumbnail from ``image/png;base64`` (optional,
        LUD-06). Can be displayed to the user when prompting the user for
        an amount.
    image_jpeg_base64: JPEG thumbnail from ``image/jpeg;base64`` (optional,
        LUD-06). Can be displayed to the user when prompting the user for
        an amount.
    identifier: Internet identifier from ``text/identifier`` (LUD-16).
        LNURL-Pay via LUD-16 requires this or ``email`` to be set.
    email: Email address from ``text/email`` (LUD-16). LNURL-Pay via LUD-16
        requires this or ``identifier`` to be set.
    description_hash: Hex-encoded SHA256 hash of raw metadata for invoice
        validation.
    raw: The original unparsed metadata string.
"""

lexe.LnurlWithdrawRequest.__doc__ = """\
The validated and parsed LNURL-withdraw request ("withdrawRequest").

Attributes:
    callback: The URL which will accept the withdraw request parameters.
    k1: A secret string which authorizes a withdrawal. WARNING: if leaked,
        anyone with this string can make a withdrawal.
    default_description: A default description to include in the invoice's
        description field.
    min_withdrawable_sats: Minimum withdrawable amount, in satoshis.
    max_withdrawable_sats: Maximum withdrawable amount, in satoshis.
    pay_link: (LUD-19) An optional LNURL-pay endpoint string, if any.
"""

lexe.Payment.__doc__ = """\
Information about a payment.

Attributes:
    index: Unique payment identifier (``<created_at_ms>-<payment_id>``).
    rail: Technical rail used: onchain, invoice, offer, spontaneous, etc.
    kind: Application-level payment kind.
    direction: Payment direction: inbound, outbound, or info.
    hash: (Lightning only) Hex-encoded payment hash.
    preimage: (Lightning only) Hex-encoded payment preimage. Serves as
        proof-of-payment for outbound. For inbound, only present if
        the payment succeeded.
    offer_id: (Offer payments only) Hex-encoded BOLT12 offer id.
    txid: (Onchain only) Hex-encoded Bitcoin txid.
    amount_sats: Payment amount in satoshis. For completed inbound invoice
        payments, this is the amount received. For pending/failed inbound
        invoice payments, this is the invoice amount (may be ``None``).
        For all other payment types, an amount is always present.
    fees_sats: Fees for this payment in satoshis. If ``partner_pk`` is set,
        the partner (not Lexe) determined the fee.
    partner_pk: Hex-encoded partner user_pk, if the fees for this payment
        were set by a Lexe partner instead of using Lexe's default fees.
    partner_prop_fee_ppm: The proportional fee set by the partner, in parts
        per million (ppm).
    partner_base_fee_sats: The base fee set by the partner, in satoshis.
    status: Payment status: pending, completed, or failed.
    status_msg: Human-readable status message, customized per payment type
        (e.g. "invoice generated", "timed out").
    address: (Onchain only) The address we sent to or received on.
    invoice: (Invoice payments only) The BOLT 11 invoice.
    client_pk: Hex-encoded public key of the Lexe SDK client which created
        this payment. (Inbound offer payments aren't tracked yet.) ``None``
        means root seed authentication or an NWC client was used, or the
        client was never recorded.
    nwc_client_pk: Hex-encoded public key of the NWC client which created
        this payment. Never set together with ``client_pk``.
    payer_name: (Offer payments only) Payer's self-reported name.
    message: (Offer/LNURL-pay payments) Payer-provided message.
    personal_note: Optional personal note attached to this payment. Can always
        be added or modified after the payment exists.
    metadata: Opaque JSON text attached when this payment was created, e.g.
        via ``pay_invoice``'s ``metadata``, returned as-is.
    priority: (Onchain send only) Confirmation priority used.
    expires_at_ms: Invoice or offer expiry time (ms since UNIX epoch),
        or ``None`` if not applicable.
    finalized_at_ms: When this payment finalized (ms since UNIX epoch),
        or ``None`` if still pending.
    created_at_ms: When this payment was created (ms since UNIX epoch).
    updated_at_ms: When this payment was last updated (ms since UNIX epoch).
"""

lexe.ClientPaymentId.__doc__ = """\
A unique, client-generated ID used by ``pay_offer`` and ``pay_onchain`` for
idempotency.

Use a fresh ID for each new payment. Reuse the same ID for retries.

Its primary purpose is to prevent accidental double payments.

Example::

    payment_id = ClientPaymentId.generate()
    print(payment_id.to_hex())
"""

_set_method_doc(lexe.ClientPaymentId, "generate", """\
Generate a random ``ClientPaymentId``.

Returns:
    A new random ClientPaymentId.
""")

_set_method_doc(lexe.ClientPaymentId, "from_hex", """\
Construct a ``ClientPaymentId`` from a 64-character lowercase hex string.

Raises:
    FfiError: If the string is not exactly 64 lowercase hex characters.
""")

_set_method_doc(lexe.ClientPaymentId, "from_bytes", """\
Construct a ``ClientPaymentId`` from exactly 32 bytes.

Raises:
    FfiError: If the input is not exactly 32 bytes.
""")

_set_method_doc(lexe.ClientPaymentId, "to_bytes", """\
Return the 32-byte id.

Returns:
    The id as raw bytes.
""")

_set_method_doc(lexe.ClientPaymentId, "to_hex", """\
Encode the id as a 64-character hex string.

Returns:
    The hex-encoded id string.
""")

lexe.PaymentSyncSummary.__doc__ = """\
Summary of a payment sync operation.

Attributes:
    latest_updated_index: The latest payment ``updated_index`` synced to the
        local payment db, or ``None`` if empty. If the caller's previous
        observed index is less than this one, new payments or payment updates
        have been synced.
    num_new: Number of new payments added to the local DB.
    num_updated: Number of existing payments that were updated.
"""

lexe.ListPaymentsResponse.__doc__ = """\
Response from listing payments.

Attributes:
    payments: Payments in the requested page.
    next_index: Cursor for fetching the next page, or ``None``
        if there are no more results.
"""

lexe.GetUpdatedPaymentsResponse.__doc__ = """\
Response from :meth:`LexeWallet.get_updated_payments`.

Attributes:
    payments: Updated payments in ascending ``updated_at`` order.
    updated_index: The ``updated_at`` index of the last payment in the
        batch. Pass as ``start_index`` on the next call to continue
        paginating. ``None`` if the batch is empty.
"""

lexe.WaitForNextPaymentResponse.__doc__ = """\
Response from :meth:`LexeWallet.wait_for_next_payment`.

Attributes:
    payment: The newly updated or created payment.
    next_start_index: The ``updated_at`` index of the returned payment.
        Pass as ``start_index`` on the next call to keep tailing.
"""

# ===================== #
# --- Pay / Analyze --- #
# ===================== #

lexe.PayableDetails.__doc__ = """\
A parsed payment method returned from analyzing a payable string.

Attributes:
    payable: The string encoding of this payment method.
    method: The parsed :class:`PaymentMethod` (Onchain, Invoice, Offer, or
        LnurlPay).
    description: Description encoded in the payable, if any.
    amount_sats: Amount in satoshis encoded in the payable, if any.
        ``None`` if the payer must specify an amount, or if
        ``min_amount_sats`` / ``max_amount_sats`` are set instead.
    min_amount_sats: Minimum payable amount in satoshis, if any.
        ``None`` if ``amount_sats`` is set.
    max_amount_sats: Maximum payable amount in satoshis, if any.
        ``None`` if ``amount_sats`` is set.
    expires_at_ms: Payable expiration time (ms since UNIX epoch), if any.
"""

lexe.ClaimableDetails.__doc__ = """\
A parsed claim method returned from analyzing a claimable string.

Attributes:
    claimable: The string encoding of this claim method.
    method: The parsed :class:`ClaimMethod` (currently only LnurlWithdraw).
    description: Description encoded in the claimable, if any.
    min_amount_sats: Minimum claimable amount in satoshis, if any.
    max_amount_sats: Maximum claimable amount in satoshis, if any.
"""

lexe.PaymentMethod.__doc__ = """\
A single payment method -- each variant corresponds with a single linear
(outbound) payment flow.

Returned as part of :class:`PayableDetails` from :meth:`LexeWallet.analyze`.

Variants:

- **ONCHAIN** -- An onchain Bitcoin payment. Attributes:

  - ``address``: The onchain Bitcoin address.
  - ``amount_sats``: Amount in satoshis, if specified. Parsed from a BIP321
    URI or BOLT11 invoice containing the onchain address.
  - ``label``: Label for the onchain address. Parsed from a BIP321 URI
    containing the onchain address.
  - ``message``: Message describing the transaction or its purpose. Parsed
    from a BIP321 URI or BOLT11 invoice containing the onchain address.

- **INVOICE** -- A BOLT11 Lightning invoice payment. Attributes:

  - ``invoice``: The parsed :class:`Invoice`.
  - ``lud12_comment``: The LUD-12 comment the payer already sent in the
    LNURL-pay callback that produced this invoice, to record as the
    payment's message. Parsed from a BIP321 URI containing the invoice.

- **OFFER** -- A BOLT12 offer payment. Attributes:

  - ``offer``: The parsed :class:`Offer`.
  - ``bip321_amount_sats``: Amount from a BIP321 URI which contained the
    offer, in satoshis.
  - ``human_bitcoin_address``: The original Human Bitcoin Address this offer
    was resolved from, if it originated from one. Includes ₿ prefix:
    ``₿user@domain``.

- **LNURL_PAY** -- An LNURL-pay payment (LUD-06). Attributes:

  - ``pay_request``: The :class:`LnurlPayRequest` intermediate.
  - ``lnurl``: An LNURL-pay URI.
  - ``lightning_address``: The Lightning Address (``user@domain``) this was
    resolved from, if it originated from one rather than a raw LNURL.

Example::

    resp = wallet.analyze("lnbc1...")
    match resp.payables[0].method:
        case PaymentMethod.INVOICE(invoice=invoice):
            print(f"BOLT11 {invoice.string}: {invoice.amount_sats} sats")
        case PaymentMethod.LNURL_PAY(lnurl=lnurl):
            print(f"LNURL-pay {lnurl}")
"""

lexe.ClaimMethod.__doc__ = """\
A single claim method -- each variant corresponds with a single linear
(inbound) payment flow.

Returned as part of :class:`ClaimableDetails` from :meth:`LexeWallet.analyze`.

Variants:

- **LNURL_WITHDRAW** -- An LNURL-withdraw claim (LUD-03). Attributes:

  - ``lnurl``: An LNURL-withdraw URI.
  - ``withdraw_request``: The :class:`LnurlWithdrawRequest` intermediate.

Example::

    resp = wallet.analyze("lnurl1...")
    match resp.claimables[0].method:
        case ClaimMethod.LNURL_WITHDRAW(lnurl=lnurl):
            print(f"LNURL-withdraw {lnurl}")
"""

lexe.AnalyzeResponse.__doc__ = """\
Response from analyzing a payment string.

Attributes:
    payables: Valid payment routes (outbound) encoded in the analyzed string,
        ordered from most recommended to least recommended.
    claimables: Valid claim routes (inbound) encoded in the analyzed string,
        e.g. LNURL-withdraw.
"""

# ================ #
# --- Invoices --- #
# ================ #

lexe.CreateInvoiceResponse.__doc__ = """\
Response from creating a Lightning invoice.

Attributes:
    index: Unique payment identifier for this invoice.
    invoice: BOLT 11 invoice string.
    description: Description encoded in the invoice, if provided.
    description_hash: Hex-encoded description hash encoded in the invoice, if
        provided.
    amount_sats: Amount in satoshis, if specified.
    created_at_ms: Invoice creation time (ms since UNIX epoch).
    expires_at_ms: Invoice expiration time (ms since UNIX epoch).
    payment_hash: Hex-encoded payment hash.
    payment_secret: Payment secret.
"""

# ============== #
# --- Offers --- #
# ============== #

lexe.CreateOfferResponse.__doc__ = """\
Response from creating a BOLT 12 offer.

Attributes:
    offer: BOLT 12 offer string.
"""

lexe.GetNextUnusedAddressResponse.__doc__ = """\
Response from getting the next unused on-chain Bitcoin address.

Attributes:
    address: An unused Bitcoin address from the wallet's on-chain keychain.
"""

lexe.PayOnchainPreflightResponse.__doc__ = """\
The response to a ``pay_onchain_preflight`` request.

Attributes:
    high_fees_sats: The fee at ``"high"`` priority, in satoshis. ``None`` if
        the wallet cannot afford it, or if it exceeds the request's
        ``fee_limit_sats``.
    normal_fees_sats: The fee at ``"normal"`` priority, in satoshis.
    background_fees_sats: The fee at ``"background"`` priority, in satoshis.
"""

lexe.GetExclusiveAddressResponse.__doc__ = """\
Response from getting an exclusive on-chain Bitcoin address.

Attributes:
    address: A Bitcoin address which has never been issued before.
"""

lexe.CheckAddressResponse.__doc__ = """\
Response from checking an exclusive address for new payments.

Attributes:
    payments: The receives to the address since the previous check, or all of
        them on the first check. Track their status with the payment APIs.
    synced_block_height: The block height this address was checked up to.
        The next check of this address reports payments at or after this
        height.
"""

lexe.CashAppBuyResponse.__doc__ = """\
Response from buying Bitcoin with Cash App.

Attributes:
    redirect_url: Redirect your user to this URL to complete the purchase; for
        the smoothest experience, have them open it on a device where Cash App
        is already set up. The bought Bitcoin lands directly into Lexe wallet.
    index: Identifier for the inbound payment funding this buy. Use it to look
        up the payment (e.g. ``get_payment``) once Cash App has funded it.
"""

lexe.GetHumanBitcoinAddressResponse.__doc__ = """\
The user's Human Bitcoin Address.

Attributes:
    human_bitcoin_address: The Human Bitcoin Address (BIP 353), e.g.
        ``₿username@lexe.app``.
    lightning_address: The Lightning Address, e.g. ``username@lexe.app``.
    offer: The BOLT 12 offer that the Human Bitcoin Address resolves to.
    updatable: Whether the username can currently be changed. Usernames are
        updatable for 24 hours after being claimed, then frozen for 90 days.
"""

lexe.PayerProofDisclosures.__doc__ = """\
The BOLT 12 invoice fields a payer proof discloses, on top of the payer id,
payment hash, payee node id, signature, and invoice features (if present)
it always carries.

Defaults to exposing ``offer_description``, ``invreq_payer_note``,
``invoice_amount``, and ``invoice_created_at``.

Attributes:
    offer_description (default: ``True``): The offer's advertised description.
        (TLV type 10)
    offer_issuer (default: ``False``): The payee's self-reported human-readable
        name. (TLV type 18)
    invreq_payer_note (default: ``True``): The message the payer sent when
        paying the offer. (TLV type 89)
    invoice_amount (default: ``True``): The amount the payee's invoice asked
        for. (TLV type 170)
    invoice_created_at (default: ``True``): The timestamp when the payee created
        the invoice. (TLV type 164)
    additional_disclosures: Raw BOLT 12 TLV types to disclose beyond the
        fields named above. Creating the proof fails if a given TLV type
        cannot be disclosed.
"""

lexe.CreatePayerProofResponse.__doc__ = """\
Response from creating a payer proof.

Attributes:
    proof: The bech32-encoded payer proof: ``lnp1...``.
"""

# ================ #
# --- Channels --- #
# ================ #

lexe.ChannelDetails.__doc__ = """\
Details about one of this node's Lightning channels.

Attributes:
    channel_id: Id of the channel, as a 64-character hex string (32 bytes).
    user_channel_id: A user-provided id for this channel that's associated
        with the channel throughout its whole lifetime, as the Lightning
        protocol channel id is only known after negotiating the channel and
        creating the funding tx. Serialized as 32-character hex string (16 bytes).
    funding_txo: The channel's funding transaction output (as an
        :class:`OutPoint`), or ``None`` if the funding transaction has not yet
        been confirmed.
    is_usable: Whether the channel can send and receive payments right now.
    channel_value_sats: The total value of the channel, in satoshis.
    our_balance_sats: Our balance in the channel, in satoshis.
    their_balance_sats: The counterparty's balance in the channel, in satoshis.
    punishment_reserve_sats: The portion of our balance that the counterparty
        requires us to keep in reserve as anti-cheating collateral, in
        satoshis. This is unspendable and does not count towards
        ``outbound_capacity_sats``.
    outbound_capacity_sats: How much of our balance is currently available to
        send, in satoshis.
    inbound_capacity_sats: How much of the counterparty's balance is available
        for us to receive, in satoshis.
"""

lexe.OutPoint.__doc__ = """\
A transaction output, identified by transaction id and output index.

Attributes:
    txid: Id of the transaction containing the output, as a 64-character hex
        string (32 bytes).
    index: Index of the output within the transaction.
"""

lexe.OpenChannelResponse.__doc__ = """\
Response from opening a Lightning channel.

Attributes:
    channel_id: Id of the newly opened channel, as a 64-character hex string
        (32 bytes).
    user_channel_id: A user-provided id for this channel that's associated
        with the channel throughout its whole lifetime, as the Lightning
        protocol channel id is only known after negotiating the channel and
        creating the funding tx. Serialized as a 32-character hex string (16 bytes).
"""

# ========================== #
# --- Client credentials --- #
# ========================== #

lexe.Scope.__doc__ = """\
A named bundle of permissions to grant a client credential.

- **READ_INFO** -- Read basic info: user identity, node version, balance,
  and channels.
- **READ_PAYMENTS** -- Read all payments.
- **READ** -- Read everything: ``READ_INFO`` + ``READ_PAYMENTS``, plus
  on-chain descriptors, Lexe SDK clients, and other miscellaneous data.
  Cannot read any secrets that would allow spending funds.
- **RECEIVE** -- Create invoices, offers, and addresses to receive to,
  resync the node, and cancel payments. Cannot determine if invoices or
  offers were actually paid.
- **MANAGE_CHANNELS** -- Open and close channels.
- **SPEND** -- Pay invoices, offers, and on-chain addresses; update payment
  notes.
- **FULL** -- Full admin access: every permission granted by other scopes,
  plus signing with the identity pubkey, managing and revoking SDK clients,
  reading encrypted files, and updating the user's Human Bitcoin Address
  and node settings.
"""

lexe.GetClientInfoResponse.__doc__ = """\
The response to a ``client_info`` request: how this wallet is authenticated
and the authorization associated with those credentials.

Attributes:
    kind: How this wallet is authenticated (root seed or client
        credentials), as a :class:`CredentialKind`.
    user_pk: Hex-encoded user public key of the node that served this
        request, or ``None`` if the node is too old to report it.
    client_pk: Hex-encoded public key of the client, or ``None`` if this
        wallet authenticated with the root seed.
    created_at_ms: Client creation time (ms since UNIX epoch), or ``None``
        if this wallet authenticated with the root seed.
    expires_at_ms: Client expiration time (ms since UNIX epoch), or ``None``
        if the client never expires. Root seed clients never expire.
    label: The label for the client, if any.
    scopes: The scope aliases granted to this client. Root seed clients hold
        the ``"full"`` scope.
    permissions: Extra permissions granted explicitly, beyond those from
        ``scopes``.
    effective_permissions: Every permission this client currently holds:
        the union of all ``scopes``' permissions plus the explicit
        ``permissions``.
    budget: The client's budget, as a :class:`BudgetInfo`, or ``None`` if
        the client has no spending limit. Root seed clients never have a
        spending limit.

**Unstable**: permission ids are not part of the stable API and may be renamed.
Avoid matching on specific ids; prefer ``scopes`` instead.
"""

lexe.CredentialKind.__doc__ = """\
How a wallet authenticates with its node.

- **ROOT_SEED** -- The wallet authenticated with the root seed itself.
- **CLIENT_CREDENTIALS** -- The wallet authenticated with revocable client
  credentials.
"""

lexe.ClientInfo.__doc__ = """\
Information about a client authorized to control a Lexe node.

Attributes:
    client_pk: Hex-encoded public key of the client.
    created_at_ms: Client creation time (ms since UNIX epoch).
    expires_at_ms: Client expiration time (ms since UNIX epoch), or ``None``
        if the client never expires.
    label: Optional label for the client.
    scopes: The scope aliases granted to this client.
    permissions: Extra permissions granted explicitly, beyond those from
        ``scopes``. Each permission grants access to a single API endpoint,
        e.g. ``"create_invoice"``.
    effective_permissions: Every permission this client currently holds:
        the union of all ``scopes``' permissions plus the explicit
        ``permissions``.
    budget: The client's budget, as a :class:`BudgetInfo`, or ``None`` if
        the client has no spending limit.

**Unstable**: permission ids are not part of the stable API and may be renamed.
Avoid matching on specific ids; prefer ``scopes`` instead.
"""

lexe.CreateClientResponse.__doc__ = """\
Response from creating a new client.

Attributes:
    client_pk: Hex-encoded public key of the created client.
    created_at_ms: Client creation time (ms since UNIX epoch).
    client_credentials: The :class:`ClientCredentials` granting the
        selected access to the node.
    effective_permissions: Every permission the client currently holds.
    budget: The client's budget, as a :class:`BudgetInfo`, or ``None`` if
        the client has no spending limit.

**Unstable**: permission ids are not part of the stable API and may be renamed.
Avoid matching on specific ids; prefer ``scopes`` instead.
"""

lexe.BudgetInfo.__doc__ = """\
Info about a client's budget.

Attributes:
    limit: The client's spending limit, including fees, denominated in
        ``currency``, as a decimal string.
    currency: The currency of ``limit`` and ``spendable``: ``"sats"`` for
        bitcoin, or an ISO 4217 code like ``"USD"``.
    reset_interval: How often the limit resets, as a
        :class:`BudgetResetInterval`. Resets happen at the start of each day,
        week, month, or year, and weeks start on Sunday. ``None`` means the
        limit never resets, so the limit applies to the client's total
        spending.
    interval_count: The number of days, weeks, months, or years between
        resets, whichever ``reset_interval`` specifies. Always >= 1. ``None``
        means the limit never resets.
    utc_offset_mins: The timezone in which resets are computed, as a UTC
        offset in minutes, e.g. ``-300`` for UTC-05:00. ``None`` means the
        limit never resets.
    next_reset_ms: When the limit next resets (ms since UNIX epoch).
        ``None`` means the limit never resets.
    spendable: How much the client can spend right now, denominated in
        ``currency``, as a decimal string.
"""

lexe.BudgetResetInterval.__doc__ = """\
How often a budget's limit resets.

- **DAILY** -- At the start of each day.
- **WEEKLY** -- At the start of each week, on Sunday.
- **MONTHLY** -- At the start of each month.
- **YEARLY** -- At the start of each year.
"""

# ===================== #
# --- User settings --- #
# ===================== #

lexe.UserSettings.__doc__ = """\
The user's node settings.

**Supported settings**

**Auto-withdraw**: Set ``auto_withdraw_threshold_sats`` and
``auto_withdraw_destination`` to run auto-withdrawals. While online, the node
periodically checks its total balance (on-chain and Lightning), and once the
balance exceeds ``auto_withdraw_threshold_sats``, the node withdraws all funds
to ``auto_withdraw_destination``. Auto-withdrawals wait while on-chain fees are
high. Set ``auto_withdraw_paused`` to pause auto-withdrawals.

**Preferred fiat currency**: Set a ``preferred_fiat_currency`` for the node to
default to when needed. Apps such as the Lexe app may also use it, e.g. to
display fiat amounts.

Attributes:
    auto_withdraw_destination: Where auto-withdrawals are sent, as an
        :class:`AutoWithdrawDestination`. ``None`` if not set.
    auto_withdraw_paused: Whether auto-withdrawals are paused.
    auto_withdraw_threshold_sats: The total balance, in satoshis, above which
        auto-withdrawal runs. At least 100,000. ``None`` if not set.
    preferred_fiat_currency: The preferred fiat currency, as an ISO 4217
        code, e.g. ``"USD"``. ``None`` if never set.
"""

lexe.AutoWithdrawDestination.__doc__ = """\
Where auto-withdrawals are sent.

Variants:

- **ADDRESS** -- A fixed on-chain address, valid for the node's network. Every
  withdrawal pays the same address. Attributes:

  - ``address``: The on-chain address.

- **UNKNOWN** -- Unknown destination from a newer node version.

Example::

    match settings.auto_withdraw_destination:
        case AutoWithdrawDestination.ADDRESS(address=address):
            print(f"Auto-withdraw address: {address}")
        case None:
            print("No auto-withdraw destination")
"""

# ================= #
# --- FfiError  --- #
# ================= #

lexe.SeedFileError.__doc__ = """\
Error type for seedphrase file operations.

Raised by :meth:`RootSeed` file I/O methods (:meth:`~RootSeed.read`,
:meth:`~RootSeed.read_from_path`, :meth:`~RootSeed.write`,
:meth:`~RootSeed.write_to_path`).

Variants:

- **NotFound** -- Seedphrase file not found. Attributes: ``path``.
- **ParseError** -- Failed to parse the seedphrase. Attributes: ``message``.
- **AlreadyExists** -- Seedphrase file already exists. Attributes: ``path``.
- **IoError** -- I/O error during the file operation. Attributes: ``message``.

Example::

    try:
        seed = RootSeed.read_from_path(path)
    except SeedFileError.NotFound as e:
        print(f"No seed at {e.path}")
    except SeedFileError.ParseError as e:
        print(f"Bad seed: {e.message}")
"""

lexe.LoadWalletError.__doc__ = """\
Error type for wallet loading operations.

Raised by :meth:`LexeWallet.load` and :meth:`AsyncLexeWallet.load`.

Variants:

- **NotFound** -- No local wallet data found for this user/environment.
- **LoadFailed** -- Failed to load the wallet. Attributes: ``message``.

Example::

    try:
        wallet = LexeWallet.load(config, creds)
    except LoadWalletError.NotFound:
        wallet = LexeWallet.fresh(config, creds)
    except LoadWalletError.LoadFailed as e:
        print(f"Load failed: {e.message}")
"""

lexe.FfiError.__doc__ = """\
Error type raised by SDK methods.

Catch this to handle Lexe SDK errors.

Methods:
    message(): Returns the error message string.

Example::

    try:
        info = wallet.node_info()
    except FfiError as e:
        print(f"SDK error: {e.message()}")
"""

_set_method_doc(lexe.FfiError, "message", """\
Returns the error message string.

Returns:
    A human-readable description of the error.
""")
