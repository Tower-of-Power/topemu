# SPDX-License-Identifier: MPL-2.0

# Context: Jaguar General tab (advanced), the execution profile. Room: ~24 characters.
option-jag-execution-profile = Execution profile
    .help = Play is faster and is the right choice for playing. Exact follows the hardware timing step by step: it is much slower, and the timing debugger and integrity claims need it. Applies when the game is opened.
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-exact = Exact
# Context: Execution profile choice, also shown in the board's status detail.
option-jag-execution-profile-play = Play

# Context: An integrity claim was attempted while running the Play profile.
jaguar-claim-play = Integrity claims require the Exact Jaguar profile.
# Context: A savestate needs a different execution profile. The slot is a number.
jaguar-state-requires-exact = Slot { $slot } requires the Exact Jaguar profile. Select Exact and reopen the game.
# Context: A savestate needs the Play schedule. The slot is a number.
jaguar-state-requires-play = Slot { $slot } requires the Play Jaguar profile. Select Play and reopen the game.

# Context: A timing debugger command was refused in the Play profile.
jaguar-debugger-requires-exact = Jaguar Play uses batched timing. Select Exact and reopen the game to use timing controls.

# Context: A savestate requires the older Play build that created it. The slot is a number.
jaguar-state-requires-older-play = Slot { $slot } requires the earlier Jaguar Play build that saved it.
