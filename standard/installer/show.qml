import QtQuick
import QtQuick.Layouts
import Alpha.Progress 1.0
import "Palette.js" as Palette

Rectangle {
    id: card
    property bool activatedInCalamares: false
    readonly property var colors: Palette.themes[job.theme]
    color: colors.base
    JobProgress { id: job; Component.onCompleted: attach() }
    Rectangle {
        anchors.fill: parent
        anchors.margins: Math.min(20, card.height / 20)
        radius: 22
        gradient: Gradient {
            GradientStop { position: 0; color: card.colors.surface }
            GradientStop { position: 1; color: card.colors.base }
        }
        border.color: card.colors.edge
    }
    RowLayout {
        anchors.centerIn: parent
        width: Math.min(parent.width - 84, 730)
        spacing: 30
        Image {
            visible: card.width > 560
            Layout.preferredWidth: Math.min(128, card.width * 0.16)
            Layout.preferredHeight: width
            fillMode: Image.PreserveAspectFit
            source: "alpha-logo.png"
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: card.height > 300 ? 14 : 7
            Text {
                Layout.fillWidth: true
                text: qsTr("Installing ALPHA OS Standard")
                color: card.colors.text
                font.pixelSize: Math.min(28, Math.max(18, card.width / 32))
                font.weight: Font.DemiBold
                wrapMode: Text.WordWrap
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 14
                Rectangle {
                    Layout.fillWidth: true
                    height: 10
                    radius: 5
                    color: card.colors.edge
                    Rectangle {
                        width: parent.width * job.fraction
                        height: parent.height
                        radius: 5
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: "#2563ed" }
                            GradientStop { position: 1; color: "#48e8ff" }
                        }
                        Behavior on width { NumberAnimation { duration: 210; easing.type: Easing.OutCubic } }
                    }
                }
                Text {
                    text: Math.floor(job.fraction * 100) + "%"
                    color: card.colors.text
                    font.pixelSize: 21
                    font.bold: true
                }
            }
            Text {
                Layout.fillWidth: true
                text: job.task
                textFormat: Text.PlainText
                color: card.colors.text
                font.pixelSize: 15
                wrapMode: Text.WrapAnywhere
                maximumLineCount: 3
                elide: Text.ElideRight
            }
            Text {
                Layout.fillWidth: true
                text: qsTr("Keep the installation media connected until setup finishes.")
                color: card.colors.muted
                font.pixelSize: 14
                wrapMode: Text.WordWrap
            }
            Text { text: "Kavinda Dananjaya"; color: card.colors.muted; font.pixelSize: 13 }
        }
    }
}
