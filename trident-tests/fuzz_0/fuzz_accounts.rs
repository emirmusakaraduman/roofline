use trident_fuzz::fuzzing::*;

/// Storage for all account addresses used in fuzz testing.
///
/// This struct serves as a centralized repository for account addresses,
/// enabling their reuse across different instruction flows and test scenarios.
///
/// Docs: https://ackee.xyz/trident/docs/latest/trident-api-macro/trident-types/fuzz-accounts/
#[derive(Default)]
pub struct AccountAddresses {
    pub owner: AddressStorage,

    pub market: AddressStorage,

    pub oracle_config: AddressStorage,

    pub oracle_feed: AddressStorage,

    pub position: AddressStorage,

    pub owner_token: AddressStorage,

    pub vault: AddressStorage,

    pub token_program: AddressStorage,

    pub lp_position: AddressStorage,

    pub system_program: AddressStorage,

    pub payer: AddressStorage,

    pub admin: AddressStorage,

    pub collateral_mint: AddressStorage,

    pub lp_mint: AddressStorage,

    pub keeper: AddressStorage,

    pub keeper_token: AddressStorage,

    pub owner_lp_token: AddressStorage,

    pub caller: AddressStorage,
}
