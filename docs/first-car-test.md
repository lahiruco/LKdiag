# First test with a real car

LKdiag has never been connected to a real adapter or car. Do this once, in this order, and stop at the first surprise.

**You need:** the car, an ELM327 or OBDLink adapter for macOS (USB, or Bluetooth that shows up as a serial port), and a factory
tester or another scan tool that you trust. Take a car from the picker that has its own list with confirmed signals.

**Before you start:** car parked outside or well ventilated, parking brake on, in P or neutral. Nobody drives during this
test. If the battery is weak, use a charger.

## 1. Adapter only

1. Plug the adapter into the car and the Mac. Ignition on, engine off.
2. `cargo run --release -p lkdiag-adapters --example check_adapter` lists the ports. Run it again with your port.
3. Expect the adapter's name, a battery voltage close to a multimeter's, at least one module and a reply to `010C`.
4. Keep the whole output. If a line says that something is missing, later steps may show "Not available" for some signals.

## 2. Standard values in the app

1. Connect, choose the make, model and year, and search for engine RPM, coolant temperature, intake air temperature and
   control module voltage.
2. Engine off: RPM is 0. After a cold night, both temperatures are close to the outside temperature.
3. Start the engine. RPM follows the dashboard, and the coolant temperature rises slowly.
4. Compare the four values with the other tool. Not at the same moment: two testers on one plug disturb each other.

## 3. Three confirmed signals of this model

1. Switch on "Confirmed only" and choose three from different modules. Leave out signals that need a session.
2. For each, write down: name, request, reply ID, value and raw value in LKdiag, and the value in the factory tester.
3. Change something that should move the value (light, door, temperature), and compare again.
4. If a value differs, **do not change the formula**. Save the log and note the raw value, year and engine.

## 4. System scan

1. Read all modules with the factory tester first, and save its report.
2. Run the scan for this model. Compare the modules and codes one by one. A module that LKdiag misses is expected; a code that
   it shows wrongly is not.
3. Look at the dashboard. There must be no new warning light, and the factory tester must find no new codes.
4. Only then tick "Also try the modules of other models of this make" and scan again.

## 5. Faults

1. Switch the ignition off. Values must disappear and say "No reply" or "Connection lost". No old number may stay.
2. Ignition on, connect again, then pull the adapter out. The app must say so and keep the log.
3. Look at the dashboard. There must be no new warning light. Read the fault memory with the factory tester before and after.

## 6. Afterwards

Save a 5-minute log as CSV and open it. Send the adapter output, the CSV, its JSON file and the notes from step 3.

Only after this, and on the same parked car: one signal that needs an extended session, then the "Advanced" switch.
