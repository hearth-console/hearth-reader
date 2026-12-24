#pragma once

#include <QtCore/QObject>

#include <cstdint>
#include <optional>

namespace hearth::reader {

// Keeps the screen on while someone reads: for the system, a page that is not
// turned yet is nobody at the computer.
class Awake : public QObject
{
public:
    void keep(bool wanted);

private:
    void hold();

    bool m_wanted = false;
    // What the desktop answered with, where it does.
    std::optional<std::uint32_t> m_cookie;
};

} // namespace hearth::reader
