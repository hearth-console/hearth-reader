import QtQuick

// A finger that touches this, and nothing else: a pointer that nobody sees does
// not choose.
TapHandler {
    acceptedDevices: PointerDevice.TouchScreen | PointerDevice.Stylus
}
