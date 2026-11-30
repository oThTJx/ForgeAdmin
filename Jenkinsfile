// Thin pointer: canonical Jenkins pipeline lives under deploy/.
// Keep a root Jenkinsfile so existing Gitee/Jenkins job paths keep working.
pipeline {
    agent any
    options {
        timestamps()
        buildDiscarder(logRotator(numToKeepStr: '20'))
        timeout(time: 45, unit: 'MINUTES')
    }
    triggers {
        pollSCM('H/15 * * * *')
    }
    stages {
        stage('Gates') {
            steps {
                sh 'bash scripts/ci.sh'
            }
        }
    }
    post {
        always {
            deleteDir()
        }
    }
}
